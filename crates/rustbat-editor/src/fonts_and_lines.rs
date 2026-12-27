//! System PC font discovery, TrueType PDF embedding, and clickable PDF text line extraction.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use lopdf::{Document, Object, ObjectId, Stream, content::Content, dictionary};

use crate::{EditorError, Result, checked_page, page_dimensions, set_resource};

/// A font family installed on the user's PC with discovered TrueType file paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledFont {
    pub family: String,
    pub regular_path: Option<PathBuf>,
    pub bold_path: Option<PathBuf>,
    pub italic_path: Option<PathBuf>,
    pub bold_italic_path: Option<PathBuf>,
}

impl InstalledFont {
    /// Choose the best matching TrueType file path for the requested bold/italic flags.
    #[must_use]
    pub fn variant_path(&self, bold: bool, italic: bool) -> Option<&Path> {
        match (bold, italic) {
            (true, true) => self
                .bold_italic_path
                .as_deref()
                .or(self.bold_path.as_deref())
                .or(self.italic_path.as_deref())
                .or(self.regular_path.as_deref()),
            (true, false) => self
                .bold_path
                .as_deref()
                .or(self.regular_path.as_deref())
                .or(self.italic_path.as_deref())
                .or(self.bold_italic_path.as_deref()),
            (false, true) => self
                .italic_path
                .as_deref()
                .or(self.regular_path.as_deref())
                .or(self.bold_italic_path.as_deref())
                .or(self.bold_path.as_deref()),
            (false, false) => self
                .regular_path
                .as_deref()
                .or(self.bold_path.as_deref())
                .or(self.italic_path.as_deref())
                .or(self.bold_italic_path.as_deref()),
        }
    }
}

/// Enumerate installed TrueType (`.ttf`) fonts on the user's PC, grouped by family name.
#[must_use]
pub fn list_installed_pc_fonts() -> Vec<InstalledFont> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut map: BTreeMap<String, InstalledFont> = BTreeMap::new();
    for face in db.faces() {
        let path = match &face.source {
            fontdb::Source::File(p) => p,
            _ => continue,
        };
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ttf"))
        {
            continue;
        }
        let Some((family, _)) = face.families.first() else {
            continue;
        };
        if family.trim().is_empty() {
            continue;
        }
        let entry = map.entry(family.clone()).or_insert_with(|| InstalledFont {
            family: family.clone(),
            regular_path: None,
            bold_path: None,
            italic_path: None,
            bold_italic_path: None,
        });
        let is_bold = face.weight.0 >= 600;
        let is_italic = matches!(face.style, fontdb::Style::Italic | fontdb::Style::Oblique);
        match (is_bold, is_italic) {
            (true, true) => {
                if entry.bold_italic_path.is_none() {
                    entry.bold_italic_path = Some(path.clone());
                }
            }
            (true, false) => {
                if entry.bold_path.is_none() {
                    entry.bold_path = Some(path.clone());
                }
            }
            (false, true) => {
                if entry.italic_path.is_none() {
                    entry.italic_path = Some(path.clone());
                }
            }
            (false, false) => {
                if entry.regular_path.is_none() {
                    entry.regular_path = Some(path.clone());
                }
            }
        }
    }
    map.into_values().collect()
}

fn winansi_byte_to_char(byte: u8) -> Option<char> {
    let cp = match byte {
        0x20..=0x7e | 0xa0..=0xff => u32::from(byte),
        0x80 => 0x20ac,
        0x82 => 0x201a,
        0x83 => 0x0192,
        0x84 => 0x201e,
        0x85 => 0x2026,
        0x86 => 0x2020,
        0x87 => 0x2021,
        0x88 => 0x02c6,
        0x89 => 0x2030,
        0x8a => 0x0160,
        0x8b => 0x2039,
        0x8c => 0x0152,
        0x8e => 0x017d,
        0x91 => 0x2018,
        0x92 => 0x2019,
        0x93 => 0x201c,
        0x94 => 0x201d,
        0x95 => 0x2022,
        0x96 => 0x2013,
        0x97 => 0x2014,
        0x98 => 0x02dc,
        0x99 => 0x2122,
        0x9a => 0x0161,
        0x9b => 0x203a,
        0x9c => 0x0153,
        0x9e => 0x017e,
        0x9f => 0x0178,
        _ => return None,
    };
    char::from_u32(cp)
}

/// Embed a local TrueType (`.ttf`) font into a PDF page's resources with WinAnsiEncoding.
pub fn embed_truetype_font(
    doc: &mut Document,
    page_id: ObjectId,
    ttf_path: &Path,
) -> Result<Vec<u8>> {
    let bytes = std::fs::read(ttf_path).map_err(|e| {
        EditorError::Pdf(format!("Could not read font {}: {e}", ttf_path.display()))
    })?;
    let face = ttf_parser::Face::parse(&bytes, 0)
        .map_err(|e| EditorError::Pdf(format!("Invalid TrueType font: {e}")))?;

    let upem = f32::from(face.units_per_em().max(1));
    let scale = 1000.0 / upem;
    let bbox = face.global_bounding_box();
    let ascent = (f32::from(face.ascender()) * scale).round() as i64;
    let descent = (f32::from(face.descender()) * scale).round() as i64;
    let cap_height = face
        .capital_height()
        .map_or((ascent as f32 * 0.72).round() as i64, |v| {
            (f32::from(v) * scale).round() as i64
        });
    let italic_angle = face.italic_angle();
    let mut flags = 32i64; // Nonsymbolic
    if face.is_monospaced() {
        flags |= 1;
    }
    if face.is_italic() {
        flags |= 64;
    }
    if face.is_bold() {
        flags |= 1 << 18;
    }

    let mut widths = Vec::with_capacity(224);
    for byte in 32u8..=255u8 {
        let w = winansi_byte_to_char(byte)
            .and_then(|ch| face.glyph_index(ch))
            .and_then(|gid| face.glyph_hor_advance(gid))
            .map_or(500i64, |adv| (f32::from(adv) * scale).round() as i64);
        widths.push(Object::Integer(w));
    }

    let is_bold = face.is_bold();
    let stem = ttf_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("CustomFont");
    let clean_name: String = stem
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect();
    let base_font = if clean_name.is_empty() {
        "RBCustomFont".to_string()
    } else {
        clean_name
    };
    let resource_name = format!("RBF_{}", base_font.chars().take(24).collect::<String>());

    let mut font_file_dict = lopdf::Dictionary::new();
    font_file_dict.set("Length1", bytes.len() as i64);
    let font_file_id = doc.add_object(Stream::new(font_file_dict, bytes));

    let descriptor_id = doc.add_object(dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => base_font.as_str(),
        "Flags" => flags,
        "FontBBox" => vec![
            Object::Integer((f32::from(bbox.x_min) * scale).round() as i64),
            Object::Integer((f32::from(bbox.y_min) * scale).round() as i64),
            Object::Integer((f32::from(bbox.x_max) * scale).round() as i64),
            Object::Integer((f32::from(bbox.y_max) * scale).round() as i64),
        ],
        "ItalicAngle" => Object::Real(f64::from(italic_angle)),
        "Ascent" => ascent,
        "Descent" => descent,
        "CapHeight" => cap_height,
        "StemV" => if is_bold { 120i64 } else { 80i64 },
        "FontFile2" => font_file_id,
    });

    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "TrueType",
        "BaseFont" => base_font.as_str(),
        "Encoding" => "WinAnsiEncoding",
        "FirstChar" => 32i64,
        "LastChar" => 255i64,
        "Widths" => widths,
        "FontDescriptor" => descriptor_id,
    });

    set_resource(
        doc,
        page_id,
        b"Font",
        resource_name.as_bytes(),
        Object::Reference(font_id),
    )?;
    Ok(resource_name.into_bytes())
}

/// A clickable, editable text line located on a PDF page.
#[derive(Clone, Debug, PartialEq)]
pub struct EditableTextLine {
    pub text: String,
    /// Normalized top-left coordinates `[x1, y1, x2, y2]` in `0.0..=1.0`.
    pub norm_rect: [f32; 4],
    pub font_size_pt: f32,
    /// Indices of the text-showing operations in `Content::decode` that produced this line.
    pub op_indices: Vec<usize>,
    /// Exact PDF baseline origin `[x, y_base]` in page points.
    pub origin_pdf: [f32; 2],
    /// Estimated line width in PDF points.
    pub width_pt: f32,
    /// Normalized font family name (e.g. `"Times New Roman"`, `"Arial"`).
    pub font_family: String,
    pub bold: bool,
    pub italic: bool,
    /// Detected fill color RGB `[0..=255]`.
    pub rgb: [u8; 3],
}

#[derive(Default)]
struct FontDecodeMap {
    two_byte: bool,
    to_unicode: HashMap<u32, String>,
    font_family: String,
    bold: bool,
    italic: bool,
    is_mono: bool,
}

fn normalize_pdf_font_name(raw_base: &str) -> (String, bool, bool, bool) {
    let without_subset = raw_base
        .split_once('+')
        .map_or(raw_base, |(_, rest)| rest)
        .trim();
    let lower = without_subset.to_ascii_lowercase();
    let bold = lower.contains("bold")
        || lower.contains("-bd")
        || lower.contains("black")
        || lower.contains("heavy")
        || lower.contains("semibold")
        || lower.contains("demi");
    let italic = lower.contains("italic") || lower.contains("oblique") || lower.contains("-it");
    let (family, is_mono) = if lower.contains("times") {
        ("Times New Roman", false)
    } else if lower.contains("courier") {
        ("Courier New", true)
    } else if lower.contains("consolas") {
        ("Consolas", true)
    } else if lower.contains("arial") || lower.contains("helvetica") {
        ("Arial", false)
    } else if lower.contains("calibri") {
        ("Calibri", false)
    } else if lower.contains("cambria") {
        ("Cambria", false)
    } else if lower.contains("segoe") {
        ("Segoe UI", false)
    } else if lower.contains("georgia") {
        ("Georgia", false)
    } else if lower.contains("verdana") {
        ("Verdana", false)
    } else if lower.contains("tahoma") {
        ("Tahoma", false)
    } else if lower.contains("garamond") {
        ("Garamond", false)
    } else {
        let base = without_subset
            .split(['-', ','])
            .next()
            .unwrap_or(without_subset)
            .trim();
        return (base.to_string(), bold, italic, lower.contains("mono"));
    };
    (family.to_string(), bold, italic, is_mono)
}

impl FontDecodeMap {
    fn decode(&self, bytes: &[u8]) -> String {
        if self.two_byte {
            let mut out = String::new();
            for pair in bytes.as_chunks::<2>().0 {
                let code = u32::from(u16::from_be_bytes([pair[0], pair[1]]));
                if let Some(s) = self.to_unicode.get(&code) {
                    out.push_str(s);
                }
            }
            return out;
        }
        let mut out = String::new();
        for &b in bytes {
            if let Some(s) = self.to_unicode.get(&u32::from(b)) {
                out.push_str(s);
            } else if let Some(ch) = winansi_byte_to_char(b) {
                out.push(ch);
            }
        }
        out
    }
}

fn parse_hex_u32(token: &str) -> Option<(u32, usize)> {
    let hex = token.trim().trim_start_matches('<').trim_end_matches('>');
    if hex.is_empty() || !hex.len().is_multiple_of(2) {
        return None;
    }
    let val = u32::from_str_radix(hex, 16).ok()?;
    Some((val, hex.len() / 2))
}

fn parse_hex_utf16(token: &str) -> Option<String> {
    let hex = token.trim().trim_start_matches('<').trim_end_matches('>');
    if hex.is_empty() || !hex.len().is_multiple_of(2) {
        return None;
    }
    if hex.len() == 2 {
        let b = u8::from_str_radix(hex, 16).ok()?;
        return char::from_u32(u32::from(b)).map(|c| c.to_string());
    }
    let mut units = Vec::new();
    for i in (0..hex.len()).step_by(4) {
        if i + 4 <= hex.len() {
            units.push(u16::from_str_radix(&hex[i..i + 4], 16).ok()?);
        }
    }
    String::from_utf16(&units).ok()
}

fn parse_tounicode_cmap(data: &[u8]) -> FontDecodeMap {
    let text = String::from_utf8_lossy(data);
    let mut map = FontDecodeMap::default();
    let mut mode = 0u8; // 1 = bfchar, 2 = bfrange
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.ends_with("beginbfchar") {
            mode = 1;
            continue;
        } else if line.ends_with("endbfchar") || line.ends_with("endbfrange") {
            mode = 0;
            continue;
        } else if line.ends_with("beginbfrange") {
            mode = 2;
            continue;
        }
        let tokens: Vec<&str> = line
            .split('<')
            .skip(1)
            .filter_map(|s| s.split('>').next())
            .collect();
        if mode == 1 {
            for pair in tokens.as_chunks::<2>().0 {
                if let (Some((code, len)), Some(dst)) =
                    (parse_hex_u32(pair[0]), parse_hex_utf16(pair[1]))
                {
                    if len >= 2 {
                        map.two_byte = true;
                    }
                    map.to_unicode.insert(code, dst);
                }
            }
        } else if mode == 2
            && tokens.len() >= 3
            && let (Some((start, len)), Some((end, _))) =
                (parse_hex_u32(tokens[0]), parse_hex_u32(tokens[1]))
        {
            if len >= 2 {
                map.two_byte = true;
            }
            if line.contains('[') {
                // Array form: <start> <end> [<dst0> <dst1> ...]
                let span = end.saturating_sub(start).min(4096) as usize;
                for (i, dst_tok) in tokens[2..].iter().take(span + 1).enumerate() {
                    if let Some(dst) = parse_hex_utf16(dst_tok) {
                        map.to_unicode.insert(start + i as u32, dst);
                    }
                }
            } else if let Some((dst_start, _)) = parse_hex_u32(tokens[2]) {
                // Scalar range form: <start> <end> <dstStart>
                let span = end.saturating_sub(start).min(4096);
                for offset in 0..=span {
                    if let Some(ch) = char::from_u32(dst_start.saturating_add(offset)) {
                        map.to_unicode.insert(start + offset, ch.to_string());
                    }
                }
            }
        }
    }
    map
}

fn load_page_font_maps(doc: &Document, page_id: ObjectId) -> HashMap<Vec<u8>, FontDecodeMap> {
    let mut maps = HashMap::new();
    let mut current = Some(page_id);
    let mut font_dict = None;
    while let Some(pid) = current {
        let Ok(page) = doc.get_dictionary(pid) else {
            break;
        };
        if let Some(fd) = page
            .get(b"Resources")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
            .and_then(|r| r.get(b"Font").ok())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
        {
            font_dict = Some(fd.clone());
            break;
        }
        current = page.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    let Some(fd) = font_dict else {
        return maps;
    };
    for (name, obj) in fd {
        let Some(dict) = doc
            .dereference(&obj)
            .ok()
            .and_then(|(_, o)| o.as_dict().ok())
        else {
            continue;
        };
        let mut decode_map = FontDecodeMap::default();
        if let Some(stream) = dict
            .get(b"ToUnicode")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_stream().ok())
        {
            let raw = stream
                .decompressed_content()
                .unwrap_or_else(|_| stream.content.clone());
            decode_map = parse_tounicode_cmap(&raw);
        }
        if let Some(base_bytes) = dict.get(b"BaseFont").ok().and_then(|o| o.as_name().ok()) {
            let base = String::from_utf8_lossy(base_bytes);
            let (family, b, it, mono) = normalize_pdf_font_name(&base);
            decode_map.font_family = family;
            decode_map.bold = b;
            decode_map.italic = it;
            decode_map.is_mono = mono;
        }
        if let Some(desc) = dict
            .get(b"FontDescriptor")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
        {
            if let Ok(w) = desc.get(b"FontWeight").and_then(Object::as_i64)
                && w >= 600
            {
                decode_map.bold = true;
            }
            if let Ok(angle) = desc.get(b"ItalicAngle").map(num_f32)
                && angle.abs() > 0.5
            {
                decode_map.italic = true;
            }
        }
        maps.insert(name, decode_map);
    }
    maps
}

fn mat_mul(a: [f32; 6], b: [f32; 6]) -> [f32; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

fn num_f32(obj: &Object) -> f32 {
    match obj {
        Object::Integer(i) => *i as f32,
        Object::Real(r) => *r as f32,
        _ => 0.0,
    }
}

struct RawRun {
    text: String,
    x1: f32,
    x2: f32,
    y_base: f32,
    font_size: f32,
    op_indices: Vec<usize>,
    font_family: String,
    bold: bool,
    italic: bool,
    rgb: [u8; 3],
}

/// Extract clickable text lines with normalized top-left bounding rectangles (`0.0..=1.0`).
pub fn extract_clickable_text_lines(
    doc: &Document,
    page_index: usize,
) -> Result<Vec<EditableTextLine>> {
    let page_id = checked_page(doc, page_index)?;
    let (pw, ph) = page_dimensions(doc, page_id).unwrap_or((612.0, 792.0));
    let pw = (pw as f32).max(1.0);
    let ph = (ph as f32).max(1.0);
    let font_maps = load_page_font_maps(doc, page_id);
    let bytes = doc.get_page_content(page_id);
    let content = Content::decode(&bytes).map_err(|e| EditorError::Pdf(e.to_string()))?;

    let mut ctm = [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut ctm_stack: Vec<[f32; 6]> = Vec::new();
    let mut tm = [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut tlm = tm;
    let mut leading = 14.0f32;
    let mut font_size = 12.0f32;
    let mut cur_font: Vec<u8> = Vec::new();
    let mut cur_rgb: [u8; 3] = [0, 0, 0];
    let mut runs: Vec<RawRun> = Vec::new();

    for (op_idx, op) in content.operations.iter().enumerate() {
        match op.operator.as_str() {
            "q" => ctm_stack.push(ctm),
            "Q" => {
                if let Some(prev) = ctm_stack.pop() {
                    ctm = prev;
                }
            }
            "rg" if op.operands.len() >= 3 => {
                cur_rgb = [
                    (num_f32(&op.operands[0]).clamp(0.0, 1.0) * 255.0).round() as u8,
                    (num_f32(&op.operands[1]).clamp(0.0, 1.0) * 255.0).round() as u8,
                    (num_f32(&op.operands[2]).clamp(0.0, 1.0) * 255.0).round() as u8,
                ];
            }
            "g" if !op.operands.is_empty() => {
                let gray = (num_f32(&op.operands[0]).clamp(0.0, 1.0) * 255.0).round() as u8;
                cur_rgb = [gray, gray, gray];
            }
            "cm" if op.operands.len() >= 6 => {
                let m = [
                    num_f32(&op.operands[0]),
                    num_f32(&op.operands[1]),
                    num_f32(&op.operands[2]),
                    num_f32(&op.operands[3]),
                    num_f32(&op.operands[4]),
                    num_f32(&op.operands[5]),
                ];
                ctm = mat_mul(ctm, m);
            }
            "BT" => {
                tm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                tlm = tm;
            }
            "Tf" if op.operands.len() >= 2 => {
                if let Ok(name) = op.operands[0].as_name() {
                    cur_font = name.to_vec();
                }
                let s = num_f32(&op.operands[1]).abs();
                if s > 0.5 {
                    font_size = s;
                }
            }
            "TL" if !op.operands.is_empty() => {
                leading = num_f32(&op.operands[0]);
            }
            "Tm" if op.operands.len() >= 6 => {
                tm = [
                    num_f32(&op.operands[0]),
                    num_f32(&op.operands[1]),
                    num_f32(&op.operands[2]),
                    num_f32(&op.operands[3]),
                    num_f32(&op.operands[4]),
                    num_f32(&op.operands[5]),
                ];
                tlm = tm;
            }
            "Td" if op.operands.len() >= 2 => {
                let tx = num_f32(&op.operands[0]);
                let ty = num_f32(&op.operands[1]);
                tlm = mat_mul(tlm, [1.0, 0.0, 0.0, 1.0, tx, ty]);
                tm = tlm;
            }
            "TD" if op.operands.len() >= 2 => {
                let tx = num_f32(&op.operands[0]);
                let ty = num_f32(&op.operands[1]);
                leading = -ty;
                tlm = mat_mul(tlm, [1.0, 0.0, 0.0, 1.0, tx, ty]);
                tm = tlm;
            }
            "T*" => {
                tlm = mat_mul(tlm, [1.0, 0.0, 0.0, 1.0, 0.0, -leading]);
                tm = tlm;
            }
            "Tj" | "'" | "\"" | "TJ" => {
                if op.operator == "'" || op.operator == "\"" {
                    tlm = mat_mul(tlm, [1.0, 0.0, 0.0, 1.0, 0.0, -leading]);
                    tm = tlm;
                }
                let fm = font_maps.get(&cur_font);
                let mut text = String::new();
                let mut kern_units = 0.0f32;
                let decode_bytes = |b: &[u8]| -> String {
                    if let Some(m) = fm {
                        m.decode(b)
                    } else {
                        b.iter()
                            .filter_map(|&byte| winansi_byte_to_char(byte))
                            .collect()
                    }
                };
                match op.operator.as_str() {
                    "TJ" => {
                        if let Some(Object::Array(items)) = op.operands.first() {
                            for item in items {
                                match item {
                                    Object::String(b, _) => text.push_str(&decode_bytes(b)),
                                    Object::Integer(n) => {
                                        let v = *n as f32;
                                        if v < -130.0 && !text.ends_with(' ') && !text.is_empty() {
                                            text.push(' ');
                                        }
                                        kern_units -= v;
                                    }
                                    Object::Real(n) => {
                                        let v = *n as f32;
                                        if v < -130.0 && !text.ends_with(' ') && !text.is_empty() {
                                            text.push(' ');
                                        }
                                        kern_units -= v;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    "\"" if op.operands.len() >= 3 => {
                        if let Object::String(b, _) = &op.operands[2] {
                            text = decode_bytes(b);
                        }
                    }
                    _ => {
                        if let Some(Object::String(b, _)) = op.operands.first() {
                            text = decode_bytes(b);
                        }
                    }
                }
                if !text.is_empty() {
                    let combined = mat_mul(tm, ctm);
                    let eff_scale = ((combined[0] * combined[0] + combined[1] * combined[1])
                        .sqrt()
                        + (combined[2] * combined[2] + combined[3] * combined[3]).sqrt())
                        * 0.5;
                    let eff_size = (font_size * eff_scale.max(0.1)).clamp(6.0, 96.0);
                    let x1 = combined[4];
                    let y_base = combined[5];
                    let (font_family, bold, italic, is_mono) = fm
                        .map(|m| (m.font_family.clone(), m.bold, m.italic, m.is_mono))
                        .unwrap_or_default();
                    let char_factor = if is_mono { 0.56 } else { 0.46 };
                    let est_w = (text.chars().count() as f32 * eff_size * char_factor)
                        + (kern_units * eff_size / 1000.0).max(0.0);
                    runs.push(RawRun {
                        text,
                        x1,
                        x2: x1 + est_w.max(eff_size * 0.25),
                        y_base,
                        font_size: eff_size,
                        op_indices: vec![op_idx],
                        font_family,
                        bold,
                        italic,
                        rgb: cur_rgb,
                    });
                    tm[4] += est_w / eff_scale.max(0.1);
                }
            }
            _ => {}
        }
    }

    // Group runs on the same baseline (top-to-bottom, left-to-right).
    runs.sort_by(|a, b| {
        b.y_base
            .partial_cmp(&a.y_base)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.x1.partial_cmp(&b.x1).unwrap_or(std::cmp::Ordering::Equal))
    });

    let mut lines: Vec<RawRun> = Vec::new();
    for run in runs {
        if let Some(prev) = lines
            .last_mut()
            .filter(|p| (p.y_base - run.y_base).abs() <= p.font_size.max(run.font_size) * 0.45)
        {
            let gap = run.x1 - prev.x2;
            if gap > prev.font_size * 0.14
                && !prev.text.ends_with(' ')
                && !run.text.starts_with(' ')
            {
                prev.text.push(' ');
            }
            prev.text.push_str(&run.text);
            prev.x1 = prev.x1.min(run.x1);
            prev.x2 = prev.x2.max(run.x2);
            prev.font_size = prev.font_size.max(run.font_size);
            prev.op_indices.extend(run.op_indices);
        } else {
            lines.push(run);
        }
    }

    let result = lines
        .into_iter()
        .filter_map(|l| {
            let trimmed = l.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if trimmed.is_empty() {
                return None;
            }
            let pad_x = 1.0f32;
            let pad_y = 0.5f32;
            let y_top_pdf = l.y_base + l.font_size * 0.80 + pad_y;
            let y_bot_pdf = l.y_base - l.font_size * 0.18 - pad_y;
            let nx1 = ((l.x1 - pad_x) / pw).clamp(0.0, 1.0);
            let nx2 = ((l.x2 + pad_x) / pw).clamp(0.0, 1.0);
            let ny1 = ((ph - y_top_pdf) / ph).clamp(0.0, 1.0);
            let ny2 = ((ph - y_bot_pdf) / ph).clamp(0.0, 1.0);
            if nx2 - nx1 < 0.01 || ny2 - ny1 < 0.005 {
                return None;
            }
            Some(EditableTextLine {
                text: trimmed,
                norm_rect: [nx1, ny1, nx2, ny2],
                font_size_pt: l.font_size.round().clamp(8.0, 72.0),
                op_indices: l.op_indices,
                origin_pdf: [l.x1, l.y_base],
                width_pt: (l.x2 - l.x1).max(24.0),
                font_family: l.font_family,
                bold: l.bold,
                italic: l.italic,
                rgb: l.rgb,
            })
        })
        .collect();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_spaces_across_separate_and_space_only_runs() {
        let mut doc = Document::with_version("1.5");
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Times-Roman",
            "Encoding" => "WinAnsiEncoding",
        });
        let stream = b"BT /F1 12 Tf \
            1 0 0 1 72 700 Tm (Ayesha, a software engineer,) Tj \
            1 0 0 1 220 700 Tm ( ) Tj \
            1 0 0 1 223 700 Tm (to a supervisory position) Tj \
            1 0 0 1 350 700 Tm ( ) Tj \
            1 0 0 1 353 700 Tm (based on her) Tj \
            1 0 0 1 420 700 Tm ( ) Tj \
            1 0 0 1 423 700 Tm (consistently good) Tj ET";
        let content_id = doc.add_object(Stream::new(lopdf::Dictionary::new(), stream.to_vec()));
        let pages_id = doc.new_object_id();
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font_id } },
            "Contents" => content_id,
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1,
            }),
        );
        let cat_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", cat_id);
        let lines = extract_clickable_text_lines(&doc, 0).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines[0].text,
            "Ayesha, a software engineer, to a supervisory position based on her consistently good"
        );
    }
}
