//! Real PDF page organization and editability inspection backed by `lopdf`.

use lopdf::{Document, Object, ObjectId, content::Content, dictionary};
use serde::{Deserialize, Serialize};

/// Color used by [`add_watermark`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatermarkColor {
    Gray(u8),
    Rgb([u8; 3]),
}

/// Metadata and encoded stream bytes for a page image XObject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageXObject {
    pub name: Vec<u8>,
    pub object_id: Option<ObjectId>,
    pub width: u32,
    pub height: u32,
    pub bits_per_component: Option<u8>,
    pub color_space: Option<Vec<u8>>,
    pub filter: Option<Vec<u8>>,
    pub stream_bytes: Vec<u8>,
}

/// Bounded byte-snapshot history with redo invalidation after a new edit.
#[derive(Clone, Debug)]
pub struct EditorHistory {
    snapshots: Vec<Vec<u8>>,
    cursor: usize,
    limit: usize,
}

impl EditorHistory {
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            snapshots: Vec::new(),
            cursor: 0,
            limit,
        }
    }
    pub fn push_bytes(&mut self, bytes: Vec<u8>) {
        if self.limit == 0 {
            return;
        }
        self.snapshots.truncate(self.cursor);
        self.snapshots.push(bytes);
        if self.snapshots.len() > self.limit {
            self.snapshots.remove(0);
        }
        self.cursor = self.snapshots.len();
    }
    pub fn undo(&mut self) -> Option<&[u8]> {
        if self.cursor <= 1 {
            return None;
        }
        self.cursor -= 1;
        self.snapshots.get(self.cursor - 1).map(Vec::as_slice)
    }
    pub fn redo(&mut self) -> Option<&[u8]> {
        if self.cursor >= self.snapshots.len() {
            return None;
        }
        self.cursor += 1;
        self.snapshots.get(self.cursor - 1).map(Vec::as_slice)
    }
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.cursor > 1
    }
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.cursor < self.snapshots.len()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EditorError {
    #[error("Page index {0} out of range")]
    PageOutOfRange(usize),
    #[error("Document must contain at least one page")]
    EmptyDocument,
    #[error("PDF edit error: {0}")]
    Pdf(String),
    #[error("Text contains characters that cannot be encoded with WinAnsiEncoding")]
    UnsupportedTextEncoding,
    #[error("Page uses a font that is not a supported WinAnsi single-byte font")]
    UnsupportedFontEncoding,
    #[error("Text `{0}` was not found in a supported text-showing operator")]
    TextNotFound(String),
    #[error("Page uses a composite font that this editor cannot safely rewrite")]
    CompositeFont,
    #[error("Page rotation must be a multiple of 90 degrees")]
    InvalidRotation,
    #[error("Page dimensions must be finite positive values")]
    InvalidPageSize,
    #[error("Page order must contain every page exactly once")]
    InvalidPageOrder,
}

/// Summary of a content-stream replacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextReplacement {
    /// Number of matching occurrences rewritten in text-showing operands.
    pub occurrences: usize,
}

/// Approximate location of an extracted text run in page points.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    pub text: String,
    pub rect_pt: [f32; 4],
}

/// A font resource found on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageFont {
    pub name: String,
    pub subtype: String,
    pub has_tounicode_cmap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// Encode text for a PDF font using WinAnsiEncoding, rejecting unsupported characters.
pub fn encode_winansi(text: &str) -> Result<Vec<u8>> {
    text.chars()
        .map(|ch| {
            let byte = match ch as u32 {
                0x20..=0x7e | 0xa0..=0xff => ch as u8,
                0x20ac => 0x80,
                0x201a => 0x82,
                0x0192 => 0x83,
                0x201e => 0x84,
                0x2026 => 0x85,
                0x2020 => 0x86,
                0x2021 => 0x87,
                0x02c6 => 0x88,
                0x2030 => 0x89,
                0x0160 => 0x8a,
                0x2039 => 0x8b,
                0x0152 => 0x8c,
                0x017d => 0x8e,
                0x2018 => 0x91,
                0x2019 => 0x92,
                0x201c => 0x93,
                0x201d => 0x94,
                0x2022 => 0x95,
                0x2013 => 0x96,
                0x2014 => 0x97,
                0x02dc => 0x98,
                0x2122 => 0x99,
                0x0161 => 0x9a,
                0x203a => 0x9b,
                0x0153 => 0x9c,
                0x017e => 0x9e,
                0x0178 => 0x9f,
                _ => return Err(EditorError::UnsupportedTextEncoding),
            };
            Ok(byte)
        })
        .collect()
}

/// Insert wrapped text with alignment and character spacing using Helvetica/WinAnsi.
#[allow(clippy::too_many_arguments)]
pub fn insert_multiline_text_box_styled(
    doc: &mut Document,
    page_index: usize,
    x_pt: f32,
    y_pt: f32,
    max_width_pt: f32,
    text: &str,
    font_size_pt: f32,
    rgb: [u8; 3],
    line_height_factor: f32,
    align: TextAlign,
    char_spacing_tc: f32,
) -> Result<()> {
    if ![
        x_pt,
        y_pt,
        max_width_pt,
        font_size_pt,
        line_height_factor,
        char_spacing_tc,
    ]
    .iter()
    .all(|v| v.is_finite())
        || max_width_pt <= 0.0
        || font_size_pt <= 0.0
        || line_height_factor <= 0.0
    {
        return Err(EditorError::InvalidPageSize);
    }
    let mut encoded = Vec::new();
    for (index, paragraph) in text.split('\n').enumerate() {
        if index > 0 {
            encoded.push(b'\n');
        }
        encoded.extend(encode_winansi(paragraph)?);
    }
    let id = checked_page(doc, page_index)?;
    let font = ensure_helvetica(doc, id)?;
    let max_chars =
        ((max_width_pt / (font_size_pt * 0.6 + char_spacing_tc.abs())).floor() as usize).max(1);
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for paragraph in encoded.split(|b| *b == b'\n') {
        let mut line = Vec::new();
        for word in paragraph.split(|b| *b == b' ').filter(|w| !w.is_empty()) {
            if !line.is_empty() && line.len() + 1 + word.len() > max_chars {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(b' ');
            }
            line.extend_from_slice(word);
        }
        lines.push(line);
    }
    let name = String::from_utf8_lossy(&font);
    let mut stream = format!(
        "q {} {} {} rg BT /{} {} Tf {} TL {} Tc\n",
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
        name,
        font_size_pt,
        font_size_pt * line_height_factor,
        char_spacing_tc
    );
    for (i, line) in lines.iter().enumerate() {
        let width = line.len() as f32 * (font_size_pt * 0.6 + char_spacing_tc);
        let offset = match align {
            TextAlign::Left => 0.0,
            TextAlign::Center => (max_width_pt - width) / 2.0,
            TextAlign::Right => max_width_pt - width,
        }
        .max(0.0);
        if i > 0 {
            stream.push_str("T* ");
        }
        stream.push_str(&format!("1 0 0 1 {} {} Tm <", x_pt + offset, y_pt));
        for byte in line {
            stream.push_str(&format!("{byte:02X}"));
        }
        stream.push_str("> Tj\n");
    }
    stream.push_str("ET Q\n");
    append_stream(doc, id, stream.into_bytes())
}

/// Font inventory and whether any font is composite (Type 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageFontInspection {
    pub fonts: Vec<PageFont>,
    pub has_composite_font: bool,
}

/// Add a wrapped, multiline Helvetica text box.
#[allow(clippy::too_many_arguments)]
pub fn insert_multiline_text_box(
    doc: &mut Document,
    page_index: usize,
    x_pt: f32,
    y_pt: f32,
    max_width_pt: f32,
    text: &str,
    font_size_pt: f32,
    rgb: [u8; 3],
    line_height_factor: f32,
) -> Result<()> {
    let encoded = text
        .split('\n')
        .map(encode_winansi)
        .collect::<Result<Vec<_>>>()?;
    if ![x_pt, y_pt, max_width_pt, font_size_pt, line_height_factor]
        .iter()
        .all(|v| v.is_finite())
        || max_width_pt <= 0.0
        || font_size_pt <= 0.0
        || line_height_factor <= 0.0
    {
        return Err(EditorError::InvalidPageSize);
    }
    let id = checked_page(doc, page_index)?;
    let font = ensure_helvetica(doc, id)?;
    let name = String::from_utf8_lossy(&font);
    let max_chars = ((max_width_pt / (font_size_pt * 0.6)).floor() as usize).max(1);
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for paragraph in encoded {
        let mut line: Vec<u8> = Vec::new();
        for word in paragraph.split(|b| *b == b' ').filter(|w| !w.is_empty()) {
            if !line.is_empty() && line.len() + 1 + word.len() > max_chars {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(b' ');
            }
            line.extend_from_slice(word);
        }
        if !line.is_empty() {
            lines.push(line);
        } else {
            lines.push(Vec::new());
        }
    }
    let mut stream = format!(
        "q {} {} {} rg BT /{} {} Tf {} TL 1 0 0 1 {} {} Tm\n",
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
        name,
        font_size_pt,
        font_size_pt * line_height_factor,
        x_pt,
        y_pt
    );
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            stream.push_str("T* ");
        }
        stream.push('<');
        for byte in line {
            stream.push_str(&format!("{byte:02X}"));
        }
        stream.push_str("> Tj\n");
    }
    stream.push_str("ET Q\n");
    append_stream(doc, id, stream.into_bytes())
}

/// Extract page text runs with approximate rectangles derived from text matrices.
pub fn extract_text_spans(doc: &Document, page_index: usize) -> Result<Vec<TextSpan>> {
    let page_id = checked_page(doc, page_index)?;
    let page_num = *doc
        .get_pages()
        .iter()
        .find_map(|(n, id)| (*id == page_id).then_some(n))
        .ok_or(EditorError::PageOutOfRange(page_index))?;
    let text = doc
        .extract_text(&[page_num])
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let mut spans = Vec::new();
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut size = 12.0f32;
    let content = Content::decode(&doc.get_page_content(page_id))
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    for op in content.operations {
        match op.operator.as_str() {
            "Tm" if op.operands.len() >= 6 => {
                x = op.operands[4].as_float().unwrap_or(0.0);
                y = op.operands[5].as_float().unwrap_or(0.0);
            }
            "Tf" if op.operands.len() >= 2 => size = op.operands[1].as_float().unwrap_or(12.0),
            "Tj" | "'" if let Some(Object::String(bytes, _)) = op.operands.first() => {
                let s = String::from_utf8_lossy(bytes).into_owned();
                if !s.is_empty() {
                    let w = (s.len() as f32 * size * 0.6).max(size * 0.3);
                    spans.push(TextSpan {
                        text: s,
                        rect_pt: [x, y - size * 0.25, x + w, y + size],
                    });
                }
            }
            _ => {}
        }
    }
    if spans.is_empty() && !text.trim().is_empty() {
        spans.push(TextSpan {
            text: text.trim().to_owned(),
            rect_pt: [0.0, 0.0, 0.0, 0.0],
        });
    }
    Ok(spans)
}

/// Set the page CropBox in PDF points.
pub fn set_page_crop_box(doc: &mut Document, page_index: usize, rect_pt: [f32; 4]) -> Result<()> {
    if rect_pt.iter().any(|v| !v.is_finite())
        || rect_pt[2] <= rect_pt[0]
        || rect_pt[3] <= rect_pt[1]
    {
        return Err(EditorError::InvalidPageSize);
    }
    let id = checked_page(doc, page_index)?;
    doc.get_object_mut(id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .set(
            "CropBox",
            rect_pt
                .iter()
                .map(|v| Object::Real(f64::from(*v)))
                .collect::<Vec<_>>(),
        );
    Ok(())
}

/// Inspect page font resource names and PDF subtypes.
pub fn inspect_page_fonts(doc: &Document, page_index: usize) -> Result<PageFontInspection> {
    let id = checked_page(doc, page_index)?;
    let mut current = Some(id);
    let mut resources = None;
    while let Some(pid) = current {
        let d = doc
            .get_dictionary(pid)
            .map_err(|e| EditorError::Pdf(e.to_string()))?;
        if let Some(r) = d
            .get(b"Resources")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
        {
            resources = Some(r.clone());
            break;
        }
        current = d.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    let mut fonts = Vec::new();
    if let Some(fd) = resources.and_then(|r| {
        r.get(b"Font")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
            .cloned()
    }) {
        for (name, obj) in fd {
            if let Some(d) = doc
                .dereference(&obj)
                .ok()
                .and_then(|(_, o)| o.as_dict().ok())
            {
                let subtype = d
                    .get(b"Subtype")
                    .ok()
                    .and_then(|o| o.as_name().ok())
                    .map(|b| String::from_utf8_lossy(b).into_owned())
                    .unwrap_or_else(|| "Unknown".into());
                fonts.push(PageFont {
                    name: String::from_utf8_lossy(&name).into_owned(),
                    subtype,
                    has_tounicode_cmap: d
                        .get(b"ToUnicode")
                        .ok()
                        .and_then(|object| doc.dereference(object).ok())
                        .is_some_and(|(_, object)| matches!(object, Object::Stream(_))),
                });
            }
        }
    }
    let has_composite_font = fonts.iter().any(|f| f.subtype == "Type0");
    Ok(PageFontInspection {
        fonts,
        has_composite_font,
    })
}

/// Replace printable ASCII text in a page's PDF text-showing operators.
///
/// This edits the actual `Tj`, `TJ`, `'`, and `"` operands and preserves all
/// surrounding graphics and text-state operators. Matching is limited to one
/// string operand at a time. Composite Type 0 fonts are rejected because their
/// character codes are not safely interchangeable with ASCII bytes. As with
/// other direct PDF text edits, replacement length may change the visual run
/// width; callers should render and review the result before saving it.
pub fn replace_page_text(
    doc: &mut Document,
    page_index: usize,
    search: &str,
    replacement: &str,
) -> Result<TextReplacement> {
    let search_bytes = encode_winansi(search)?;
    let replacement_bytes = encode_winansi(replacement)?;
    if search_bytes.is_empty() {
        return Err(EditorError::UnsupportedTextEncoding);
    }

    let pages: Vec<(u32, ObjectId)> = doc.get_pages().into_iter().collect();
    let &(_page_number, page_id) = pages
        .get(page_index)
        .ok_or(EditorError::PageOutOfRange(page_index))?;
    validate_page_winansi_fonts(doc, page_id)?;

    let bytes = doc.get_page_content(page_id);
    let mut content =
        Content::decode(&bytes).map_err(|error| EditorError::Pdf(error.to_string()))?;
    let mut occurrences = 0;
    for operation in &mut content.operations {
        if !matches!(operation.operator.as_str(), "Tj" | "TJ" | "'" | "\"") {
            continue;
        }
        for operand in &mut operation.operands {
            occurrences += replace_in_text_object(operand, &search_bytes, &replacement_bytes);
        }
    }
    if occurrences == 0 {
        return Err(EditorError::TextNotFound(search.to_owned()));
    }

    let encoded = content
        .encode()
        .map_err(|error| EditorError::Pdf(error.to_string()))?;
    let stream_id = doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), encoded));
    doc.get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(|error| EditorError::Pdf(error.to_string()))?
        .set("Contents", Object::Reference(stream_id));
    Ok(TextReplacement { occurrences })
}

fn replace_in_text_object(object: &mut Object, search: &[u8], replacement: &[u8]) -> usize {
    match object {
        Object::String(bytes, _) => replace_bytes(bytes, search, replacement),
        Object::Array(items) => items
            .iter_mut()
            .map(|item| replace_in_text_object(item, search, replacement))
            .sum(),
        _ => 0,
    }
}

fn replace_bytes(bytes: &mut Vec<u8>, search: &[u8], replacement: &[u8]) -> usize {
    let mut occurrences = 0;
    let mut offset = 0;
    while let Some(relative) = bytes[offset..]
        .windows(search.len())
        .position(|window| window == search)
    {
        let start = offset + relative;
        let end = start + search.len();
        bytes.splice(start..end, replacement.iter().copied());
        offset = start + replacement.len();
        occurrences += 1;
        if offset >= bytes.len() {
            break;
        }
    }
    occurrences
}

fn validate_page_winansi_fonts(doc: &Document, page_id: ObjectId) -> Result<()> {
    let mut current = Some(page_id);
    while let Some(id) = current {
        let Ok(page) = doc.get_dictionary(id) else {
            return Ok(());
        };
        if let Some(resources) = page
            .get(b"Resources")
            .ok()
            .and_then(|object| doc.dereference(object).ok())
            .and_then(|(_, object)| object.as_dict().ok())
            && let Some(fonts) = resources
                .get(b"Font")
                .ok()
                .and_then(|object| doc.dereference(object).ok())
                .and_then(|(_, object)| object.as_dict().ok())
        {
            for (_, font) in fonts {
                let Some(font) = doc
                    .dereference(font)
                    .ok()
                    .and_then(|(_, f)| f.as_dict().ok())
                else {
                    return Err(EditorError::UnsupportedFontEncoding);
                };
                let subtype = font.get(b"Subtype").ok().and_then(|o| o.as_name().ok());
                if subtype == Some(b"Type0") {
                    return Err(EditorError::CompositeFont);
                }
                if subtype != Some(b"Type1") && subtype != Some(b"TrueType") {
                    return Err(EditorError::UnsupportedFontEncoding);
                }
                let base_font = font.get(b"BaseFont").ok().and_then(|o| o.as_name().ok());
                let standard = base_font.is_some_and(|n| {
                    [
                        b"Helvetica".as_slice(),
                        b"Times-Roman",
                        b"Courier",
                        b"Symbol",
                        b"ZapfDingbats",
                    ]
                    .contains(&n)
                });
                let encoding = font.get(b"Encoding").ok();
                let winansi = encoding.and_then(|o| o.as_name().ok()) == Some(b"WinAnsiEncoding");
                if !winansi && !standard {
                    return Err(EditorError::UnsupportedFontEncoding);
                }
            }
            return Ok(());
        }
        current = page
            .get(b"Parent")
            .ok()
            .and_then(|parent| parent.as_reference().ok());
    }
    Ok(())
}

pub type Result<T> = std::result::Result<T, EditorError>;

/// Classification distinguishing genuinely editable text from scanned/image pages.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PageContentKind {
    EditableText,
    EmptyOrGraphics,
    ImageOnlyOrScanned,
}

/// Inspect whether a 0-based page contains extractable text operators.
#[must_use]
pub fn classify_page(doc: &Document, page_index: usize) -> PageContentKind {
    let pages: Vec<(u32, ObjectId)> = doc.get_pages().into_iter().collect();
    let Some(&(page_num, page_id)) = pages.get(page_index) else {
        return PageContentKind::EmptyOrGraphics;
    };
    let text = doc.extract_text(&[page_num]).unwrap_or_default();
    if !text.trim().is_empty() {
        return PageContentKind::EditableText;
    }
    if page_has_image_xobject(doc, page_id) {
        PageContentKind::ImageOnlyOrScanned
    } else {
        PageContentKind::EmptyOrGraphics
    }
}

fn page_has_image_xobject(doc: &Document, page_id: ObjectId) -> bool {
    let mut current = Some(page_id);
    while let Some(id) = current {
        let Ok(page) = doc.get_dictionary(id) else {
            return false;
        };
        if let Some(xobjects) = page
            .get(b"Resources")
            .ok()
            .and_then(|object| doc.dereference(object).ok())
            .and_then(|(_, object)| object.as_dict().ok())
            .and_then(|resources| resources.get(b"XObject").ok())
            .and_then(|object| doc.dereference(object).ok())
            .and_then(|(_, object)| object.as_dict().ok())
        {
            return xobjects.iter().any(|(_, xobject)| {
                doc.dereference(xobject)
                    .ok()
                    .and_then(|(_, xobject)| xobject.as_dict().ok())
                    .and_then(|xobject| xobject.get(b"Subtype").ok())
                    .and_then(|subtype| subtype.as_name().ok())
                    .is_some_and(|subtype| subtype == b"Image")
            });
        }
        current = page
            .get(b"Parent")
            .ok()
            .and_then(|parent| parent.as_reference().ok());
    }
    false
}

/// Rotate a 0-based page by `delta_deg` (multiple of 90).
pub fn rotate_page(doc: &mut Document, page_index: usize, delta_deg: i64) -> Result<u16> {
    if delta_deg % 90 != 0 {
        return Err(EditorError::InvalidRotation);
    }
    let pages: Vec<(u32, ObjectId)> = doc.get_pages().into_iter().collect();
    let &(_num, page_id) = pages
        .get(page_index)
        .ok_or(EditorError::PageOutOfRange(page_index))?;
    let dict = doc
        .get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let current = dict
        .get(b"Rotate")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(0);
    let next = (current.rem_euclid(360) + delta_deg.rem_euclid(360)).rem_euclid(360);
    dict.set("Rotate", next);
    Ok(next as u16)
}

/// Reorder pages according to `new_order` (permutation of 0-based indices).
pub fn reorder_pages(doc: &mut Document, new_order: &[usize]) -> Result<()> {
    if new_order.is_empty() {
        return Err(EditorError::EmptyDocument);
    }
    let pages: Vec<(u32, ObjectId)> = doc.get_pages().into_iter().collect();
    if new_order.len() != pages.len() {
        return Err(EditorError::InvalidPageOrder);
    }
    let mut seen = vec![false; pages.len()];
    let mut kids = Vec::with_capacity(new_order.len());
    for &idx in new_order {
        let &(_num, obj_id) = pages.get(idx).ok_or(EditorError::PageOutOfRange(idx))?;
        if std::mem::replace(&mut seen[idx], true) {
            return Err(EditorError::InvalidPageOrder);
        }
        kids.push(Object::Reference(obj_id));
    }
    let pages_id = doc
        .catalog()
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .get(b"Pages")
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .as_reference()
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let pages_dict = doc
        .get_object_mut(pages_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    pages_dict.set("Count", kids.len() as i64);
    pages_dict.set("Kids", Object::Array(kids));
    Ok(())
}

/// Reverse the order of all pages in the document.
pub fn reverse_pages(doc: &mut Document) -> Result<()> {
    let count = doc.get_pages().len();
    if count == 0 {
        return Err(EditorError::EmptyDocument);
    }
    let order: Vec<usize> = (0..count).rev().collect();
    reorder_pages(doc, &order)
}

/// Insert a blank page of the given size (in points) at `insert_at`.
pub fn insert_blank_page(
    doc: &mut Document,
    insert_at: usize,
    width_pt: f32,
    height_pt: f32,
) -> Result<()> {
    if !width_pt.is_finite() || !height_pt.is_finite() || width_pt <= 0.0 || height_pt <= 0.0 {
        return Err(EditorError::InvalidPageSize);
    }
    let pages_id = doc
        .catalog()
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .get(b"Pages")
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .as_reference()
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let insert_at = {
        let pages_dict = doc
            .get_object(pages_id)
            .and_then(Object::as_dict)
            .map_err(|e| EditorError::Pdf(e.to_string()))?;
        let kids = pages_dict
            .get(b"Kids")
            .ok()
            .and_then(|o| o.as_array().ok())
            .map_or(0, |items| items.len());
        if insert_at > kids {
            return Err(EditorError::PageOutOfRange(insert_at));
        }
        insert_at
    };
    let new_page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(f64::from(width_pt)),
            Object::Real(f64::from(height_pt)),
        ],
    });
    let pages_dict = doc
        .get_object_mut(pages_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let mut kids = pages_dict
        .get(b"Kids")
        .ok()
        .and_then(|o| o.as_array().ok())
        .cloned()
        .unwrap_or_default();
    let idx = insert_at;
    kids.insert(idx, Object::Reference(new_page_id));
    pages_dict.set("Count", kids.len() as i64);
    pages_dict.set("Kids", Object::Array(kids));
    Ok(())
}

fn checked_page(doc: &Document, page_index: usize) -> Result<ObjectId> {
    doc.get_pages()
        .values()
        .nth(page_index)
        .copied()
        .ok_or(EditorError::PageOutOfRange(page_index))
}

fn printable_ascii(text: &str) -> bool {
    text.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

#[allow(clippy::collapsible_if)]
fn page_dimensions(doc: &Document, page_id: ObjectId) -> Result<(f64, f64)> {
    let mut id = Some(page_id);
    while let Some(current) = id {
        let dict = doc
            .get_dictionary(current)
            .map_err(|e| EditorError::Pdf(e.to_string()))?;
        if let Some(box_obj) = dict
            .get(b"MediaBox")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok())
        {
            if box_obj.len() == 4 {
                let nums: Option<Vec<f64>> = box_obj
                    .iter()
                    .map(|o| match o {
                        Object::Integer(n) => Some(*n as f64),
                        Object::Real(n) => Some(*n),
                        _ => None,
                    })
                    .collect();
                if let Some(n) = nums {
                    return Ok((n[2] - n[0], n[3] - n[1]));
                }
            }
        }
        id = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    Err(EditorError::InvalidPageSize)
}

fn set_resource(
    doc: &mut Document,
    page_id: ObjectId,
    category: &[u8],
    name: &[u8],
    value: Object,
) -> Result<()> {
    let inherited = {
        let mut current = Some(page_id);
        let mut found = None;
        while let Some(id) = current {
            let dict = doc
                .get_dictionary(id)
                .map_err(|e| EditorError::Pdf(e.to_string()))?;
            if let Some(res) = dict
                .get(b"Resources")
                .ok()
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_dict().ok())
            {
                found = Some(res.clone());
                break;
            }
            current = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
        }
        found.unwrap_or_default()
    };
    let category_dict = inherited
        .get(category)
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    let mut merged = inherited;
    merged.set(category, category_dict);
    let page = doc
        .get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    page.set("Resources", merged);
    let resources = page
        .get_mut(b"Resources")
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    if !resources.has(category) {
        resources.set(category, lopdf::Dictionary::new());
    }
    resources
        .get_mut(category)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .set(name, value);
    Ok(())
}

fn append_stream(doc: &mut Document, page_id: ObjectId, bytes: Vec<u8>) -> Result<()> {
    let stream_id = doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), bytes));
    let page = doc
        .get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let contents = page.get(b"Contents").ok().cloned();
    let next = match contents {
        None => Object::Reference(stream_id),
        Some(Object::Array(mut a)) => {
            a.push(Object::Reference(stream_id));
            Object::Array(a)
        }
        Some(other) => Object::Array(vec![other, Object::Reference(stream_id)]),
    };
    page.set("Contents", next);
    Ok(())
}

fn ensure_helvetica(doc: &mut Document, page_id: ObjectId) -> Result<Vec<u8>> {
    let font_id = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let name = b"RBHelvetica".to_vec();
    set_resource(doc, page_id, b"Font", &name, Object::Reference(font_id))?;
    Ok(name)
}

/// Append a WinAnsi Helvetica text box to a page.
pub fn insert_text_box(
    doc: &mut Document,
    page_index: usize,
    x_pt: f32,
    y_pt: f32,
    text: &str,
    font_size_pt: f32,
    rgb: [u8; 3],
) -> Result<()> {
    let encoded = encode_winansi(text)?;
    if !x_pt.is_finite() || !y_pt.is_finite() || !font_size_pt.is_finite() || font_size_pt <= 0.0 {
        return Err(EditorError::InvalidPageSize);
    }
    let id = checked_page(doc, page_index)?;
    let font = ensure_helvetica(doc, id)?;
    let name = String::from_utf8_lossy(&font);
    let stream = format!(
        "q {} {} {} rg BT /{} {} Tf 1 0 0 1 {} {} Tm <{}> Tj ET Q\n",
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
        name,
        font_size_pt,
        x_pt,
        y_pt,
        encoded
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>()
    );
    append_stream(doc, id, stream.into_bytes())
}

/// Remove a page while retaining at least one page in the document.
pub fn delete_page(doc: &mut Document, page_index: usize) -> Result<()> {
    let pages = doc.get_pages();
    if pages.len() <= 1 {
        return Err(EditorError::EmptyDocument);
    }
    checked_page(doc, page_index)?;
    let pages_id = doc
        .catalog()
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .get(b"Pages")
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .as_reference()
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let kids = doc
        .get_object_mut(pages_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let mut children = kids
        .get(b"Kids")
        .and_then(Object::as_array)
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .clone();
    children.remove(page_index);
    kids.set("Count", children.len() as i64);
    kids.set("Kids", Object::Array(children));
    Ok(())
}

/// Clone a page dictionary and insert it immediately after its source page.
pub fn duplicate_page(doc: &mut Document, page_index: usize) -> Result<()> {
    let pages = doc.get_pages();
    let source = *pages
        .values()
        .nth(page_index)
        .ok_or(EditorError::PageOutOfRange(page_index))?;
    let pages_id = doc
        .catalog()
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .get(b"Pages")
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .as_reference()
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let mut clone = doc
        .get_dictionary(source)
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .clone();
    clone.set("Parent", pages_id);
    let new_id = doc.add_object(clone);
    let tree = doc
        .get_object_mut(pages_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| EditorError::Pdf(e.to_string()))?;
    let mut kids = tree
        .get(b"Kids")
        .and_then(Object::as_array)
        .map_err(|e| EditorError::Pdf(e.to_string()))?
        .clone();
    kids.insert(page_index + 1, Object::Reference(new_id));
    tree.set("Count", kids.len() as i64);
    tree.set("Kids", Object::Array(kids));
    Ok(())
}

/// Add centered diagonal watermark text to every page.
pub fn add_watermark(
    doc: &mut Document,
    text: &str,
    opacity_rgb_or_gray: WatermarkColor,
    font_size_pt: f32,
) -> Result<()> {
    if !printable_ascii(text) {
        return Err(EditorError::UnsupportedTextEncoding);
    }
    if !font_size_pt.is_finite() || font_size_pt <= 0.0 {
        return Err(EditorError::InvalidPageSize);
    }
    let ids: Vec<_> = doc.get_pages().values().copied().collect();
    if ids.is_empty() {
        return Err(EditorError::EmptyDocument);
    }
    for id in ids {
        let (w, h) = page_dimensions(doc, id)?;
        let font = ensure_helvetica(doc, id)?;
        let name = String::from_utf8_lossy(&font);
        let color = match opacity_rgb_or_gray {
            WatermarkColor::Gray(g) => format!("{} g", g as f32 / 255.0),
            WatermarkColor::Rgb(c) => format!(
                "{} {} {} rg",
                c[0] as f32 / 255.0,
                c[1] as f32 / 255.0,
                c[2] as f32 / 255.0
            ),
        };
        let escaped = text
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        let s = format!(
            "q {} BT /{} {} Tf 0.7071 0.7071 -0.7071 0.7071 {} {} Tm ({}) Tj ET Q\n",
            color,
            name,
            font_size_pt,
            w / 2.0,
            h / 2.0,
            escaped
        );
        append_stream(doc, id, s.into_bytes())?;
    }
    Ok(())
}

/// Add centered bottom page numbers to all pages.
pub fn add_page_numbers(doc: &mut Document, start_num: u32, font_size_pt: f32) -> Result<()> {
    if !font_size_pt.is_finite() || font_size_pt <= 0.0 {
        return Err(EditorError::InvalidPageSize);
    }
    let pages: Vec<_> = doc.get_pages().values().copied().collect();
    if pages.is_empty() {
        return Err(EditorError::EmptyDocument);
    }
    for (i, id) in pages.into_iter().enumerate() {
        let (w, _) = page_dimensions(doc, id)?;
        let font = ensure_helvetica(doc, id)?;
        let name = String::from_utf8_lossy(&font);
        let n = start_num
            .checked_add(i as u32)
            .ok_or_else(|| EditorError::Pdf("page number overflow".into()))?;
        let s = format!(
            "BT /{} {} Tf 1 0 0 1 {} 24 Tm ({}) Tj ET\n",
            name,
            font_size_pt,
            w / 2.0,
            n
        );
        append_stream(doc, id, s.into_bytes())?;
    }
    Ok(())
}

/// Extract image XObjects directly referenced by a page's resources.
pub fn extract_page_images(doc: &Document, page_index: usize) -> Result<Vec<ImageXObject>> {
    let id = checked_page(doc, page_index)?;
    let mut current = Some(id);
    let mut resources = None;
    while let Some(pid) = current {
        let d = doc
            .get_dictionary(pid)
            .map_err(|e| EditorError::Pdf(e.to_string()))?;
        if let Some(r) = d
            .get(b"Resources")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
        {
            resources = Some(r.clone());
            break;
        }
        current = d.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    let Some(res) = resources else {
        return Ok(Vec::new());
    };
    let Some(xos) = res
        .get(b"XObject")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (name, obj) in xos {
        let (oid, ob) = match obj {
            Object::Reference(r) => (
                *r,
                doc.get_object(*r)
                    .map_err(|e| EditorError::Pdf(e.to_string()))?,
            ),
            _ => ((0, 0), obj),
        };
        let Ok(st) = ob.as_stream() else { continue };
        if st.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) != Some(b"Image") {
            continue;
        }
        let num = |key: &[u8]| st.dict.get(key).ok().and_then(|o| o.as_i64().ok());
        let nm = |key: &[u8]| {
            st.dict
                .get(key)
                .ok()
                .and_then(|o| o.as_name().ok())
                .map(ToOwned::to_owned)
        };
        let filter = st.dict.get(b"Filter").ok().and_then(|f| match f {
            Object::Name(n) => Some(n.clone()),
            Object::Array(a) => a
                .first()
                .and_then(|o| o.as_name().ok())
                .map(ToOwned::to_owned),
            _ => None,
        });
        out.push(ImageXObject {
            name: name.clone(),
            object_id: if oid == (0, 0) { None } else { Some(oid) },
            width: num(b"Width").unwrap_or(0) as u32,
            height: num(b"Height").unwrap_or(0) as u32,
            bits_per_component: num(b"BitsPerComponent").map(|n| n as u8),
            color_space: nm(b"ColorSpace"),
            filter,
            stream_bytes: st.content.clone(),
        });
    }
    Ok(out)
}

/// Insert raw interleaved 8-bit RGB pixels and draw the image on a page.
#[allow(clippy::too_many_arguments)]
pub fn insert_rgb_image_xobject(
    doc: &mut Document,
    page_index: usize,
    x_pt: f32,
    y_pt: f32,
    w_pt: f32,
    h_pt: f32,
    px_w: u32,
    px_h: u32,
    rgb_bytes: &[u8],
) -> Result<()> {
    let id = checked_page(doc, page_index)?;
    let expected = (px_w as usize)
        .checked_mul(px_h as usize)
        .and_then(|n| n.checked_mul(3))
        .ok_or_else(|| EditorError::Pdf("image dimensions overflow".into()))?;
    if px_w == 0
        || px_h == 0
        || rgb_bytes.len() != expected
        || ![x_pt, y_pt, w_pt, h_pt].iter().all(|v| v.is_finite())
        || w_pt <= 0.0
        || h_pt <= 0.0
    {
        return Err(EditorError::InvalidPageSize);
    }
    let image_id=doc.add_object(lopdf::Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Image","Width"=>px_w as i64,"Height"=>px_h as i64,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},rgb_bytes.to_vec()));
    let name = b"RBImage";
    set_resource(doc, id, b"XObject", name, Object::Reference(image_id))?;
    append_stream(
        doc,
        id,
        format!(
            "q {} 0 0 {} {} {} cm /RBImage Do Q\n",
            w_pt, h_pt, x_pt, y_pt
        )
        .into_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winansi_encodes_western_text_and_rejects_unmapped() {
        assert_eq!(
            encode_winansi("caf\u{e9} \u{fc} \u{f1} \u{2014} \u{20ac}").unwrap(),
            vec![99, 97, 102, 0xe9, 32, 0xfc, 32, 0xf1, 32, 0x97, 32, 0x80]
        );
        assert!(encode_winansi("snowman \u{2603}").is_err());
    }

    #[test]
    fn styled_multiline_text_emits_winansi_and_alignment_state() {
        let mut doc =
            Document::load_mem(&create_test_pdf("Styled", &[("One", "Base")]).unwrap()).unwrap();
        insert_multiline_text_box_styled(
            &mut doc,
            0,
            40.0,
            100.0,
            160.0,
            "caf\u{e9}\nA longer second line",
            12.0,
            [10, 20, 30],
            1.3,
            TextAlign::Center,
            0.5,
        )
        .unwrap();
        let bytes = doc.get_page_content(*doc.get_pages().values().next().unwrap());
        let content = String::from_utf8_lossy(&bytes);
        assert!(content.contains("0.5 Tc"));
        assert!(content.contains("<636166E9> Tj"));
        assert!(content.contains("Tm"));
    }

    #[test]
    fn winansi_text_boxes_and_replacement_survive_save_reload() {
        let mut doc =
            Document::load_mem(&create_test_pdf("WinAnsi", &[("One", "cafe")]).unwrap()).unwrap();
        let text = "\u{201c}caf\u{e9}\u{201d}\u{2014} \u{a9}";
        insert_text_box(&mut doc, 0, 20.0, 40.0, text, 12.0, [0; 3]).unwrap();
        insert_multiline_text_box(
            &mut doc,
            0,
            20.0,
            20.0,
            200.0,
            "caf\u{e9} \u{2014}\n\u{a9}\u{201d}",
            12.0,
            [0; 3],
            1.2,
        )
        .unwrap();
        assert_eq!(
            replace_page_text(&mut doc, 0, "cafe", "caf\u{e9}")
                .unwrap()
                .occurrences,
            1
        );
        let mut saved = Vec::new();
        doc.save_to(&mut saved).unwrap();
        let reopened = Document::load_mem(&saved).unwrap();
        let page = *reopened.get_pages().values().next().unwrap();
        let raw_stream = reopened.get_page_content(page);
        let stream = String::from_utf8_lossy(&raw_stream);
        assert!(stream.contains("<93636166E9949720A9>"));
        assert!(stream.contains("<636166E92097>"));
        assert!(stream.contains("<A994>"));
        assert!(
            raw_stream
                .windows(4)
                .any(|bytes| bytes == [b'c', b'a', b'f', 0xe9])
        );
    }

    #[test]
    fn unsupported_text_and_composite_replacement_fail_cleanly() {
        let mut doc =
            Document::load_mem(&create_test_pdf("WinAnsi", &[("One", "cafe")]).unwrap()).unwrap();
        assert!(matches!(
            insert_text_box(&mut doc, 0, 0.0, 0.0, "snowman \u{2603}", 12.0, [0; 3]),
            Err(EditorError::UnsupportedTextEncoding)
        ));
        assert!(matches!(
            insert_multiline_text_box(
                &mut doc,
                0,
                0.0,
                0.0,
                100.0,
                "valid\n\u{2603}",
                12.0,
                [0; 3],
                1.2
            ),
            Err(EditorError::UnsupportedTextEncoding)
        ));
        assert!(matches!(
            replace_page_text(&mut doc, 0, "cafe", "snowman \u{2603}"),
            Err(EditorError::UnsupportedTextEncoding)
        ));
        assert!(matches!(
            replace_page_text(&mut doc, 0, "caf\u{e9}", "\u{2603}"),
            Err(EditorError::UnsupportedTextEncoding)
        ));
    }

    #[test]
    fn composite_font_replacement_refuses_without_changing_existing_content() {
        let mut doc =
            Document::load_mem(&create_test_pdf("Composite", &[("One", "cafe")]).unwrap()).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "ExampleCIDFont",
            "Encoding" => "Identity-H", "DescendantFonts" => Vec::<Object>::new(),
        });
        let page = doc.get_object_mut(page_id).unwrap().as_dict_mut().unwrap();
        page.set(
            "Resources",
            dictionary! { "Font" => dictionary! { "CIDFont" => Object::Reference(font_id) } },
        );
        let before_stream = doc.get_page_content(page_id);
        let before_contents = doc
            .get_object(page_id)
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"Contents")
            .unwrap()
            .clone();

        assert!(matches!(
            replace_page_text(&mut doc, 0, "cafe", "tea"),
            Err(EditorError::CompositeFont)
        ));
        assert_eq!(doc.get_page_content(page_id), before_stream);
        assert_eq!(
            doc.get_object(page_id)
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"Contents")
                .unwrap(),
            &before_contents
        );
    }
    use rustbat_pdf::create_test_pdf;

    #[test]
    fn rotates_reorders_inserts_and_classifies_pages() {
        let bytes = create_test_pdf("Edit Test", &[("One", "Text"), ("Two", "More")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        assert_eq!(classify_page(&doc, 0), PageContentKind::EditableText);
        assert_eq!(rotate_page(&mut doc, 0, 90).unwrap(), 90);
        reverse_pages(&mut doc).unwrap();
        insert_blank_page(&mut doc, 1, 612.0, 792.0).unwrap();
        assert_eq!(doc.get_pages().len(), 3);
        assert_eq!(classify_page(&doc, 1), PageContentKind::EmptyOrGraphics);
    }

    #[test]
    fn track_b_page_and_content_operations_round_trip() {
        let bytes = create_test_pdf("Track B", &[("One", "Original"), ("Two", "Second")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        insert_text_box(&mut doc, 0, 40.0, 60.0, "Hello (PDF)", 14.0, [20, 80, 200]).unwrap();
        assert!(insert_text_box(&mut doc, 9, 0.0, 0.0, "x", 12.0, [0; 3]).is_err());
        assert!(matches!(
            insert_text_box(&mut doc, 0, 0.0, 0.0, "\u{4e2d}", 12.0, [0; 3]),
            Err(EditorError::UnsupportedTextEncoding)
        ));
        add_watermark(&mut doc, "DRAFT", WatermarkColor::Gray(170), 24.0).unwrap();
        add_page_numbers(&mut doc, 7, 10.0).unwrap();
        duplicate_page(&mut doc, 0).unwrap();
        assert_eq!(doc.get_pages().len(), 3);
        delete_page(&mut doc, 1).unwrap();
        assert_eq!(doc.get_pages().len(), 2);
        assert!(delete_page(&mut doc, 99).is_err());
        let mut saved = Vec::new();
        doc.save_to(&mut saved).unwrap();
        let reopened = Document::load_mem(&saved).unwrap();
        assert_eq!(reopened.get_pages().len(), 2);
        assert!(
            !reopened
                .get_page_content(*reopened.get_pages().values().next().unwrap())
                .is_empty()
        );
        let mut only =
            Document::load_mem(&create_test_pdf("One", &[("Only", "Page")]).unwrap()).unwrap();
        assert!(matches!(
            delete_page(&mut only, 0),
            Err(EditorError::EmptyDocument)
        ));
    }

    #[test]
    fn track_b_images_and_history_round_trip() {
        let bytes = create_test_pdf("Images", &[("One", "Text")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        assert!(extract_page_images(&doc, 4).is_err());
        assert!(extract_page_images(&doc, 0).unwrap().is_empty());
        let pixels = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        assert!(
            insert_rgb_image_xobject(&mut doc, 0, 10.0, 20.0, 40.0, 20.0, 2, 2, &pixels[..9])
                .is_err()
        );
        insert_rgb_image_xobject(&mut doc, 0, 10.0, 20.0, 40.0, 20.0, 2, 2, &pixels).unwrap();
        let mut saved = Vec::new();
        doc.save_to(&mut saved).unwrap();
        let reopened = Document::load_mem(&saved).unwrap();
        let images = extract_page_images(&reopened, 0).unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!((images[0].width, images[0].height), (2, 2));
        assert_eq!(images[0].stream_bytes, pixels);

        let mut history = EditorHistory::new(2);
        assert!(!history.can_undo());
        history.push_bytes(vec![1]);
        history.push_bytes(vec![2]);
        history.push_bytes(vec![3]);
        assert_eq!(history.undo(), Some(&[2][..]));
        assert!(history.can_redo());
        history.push_bytes(vec![4]);
        assert!(!history.can_redo());
        assert_eq!(history.undo(), Some(&[2][..]));
        assert_eq!(history.redo(), Some(&[4][..]));
    }

    #[test]
    fn multiline_text_edit_and_image_replacement_survive_save_reload() {
        let mut doc =
            Document::load_mem(&create_test_pdf("Edit round trip", &[("One", "Base")]).unwrap())
                .unwrap();
        insert_multiline_text_box(
            &mut doc,
            0,
            40.0,
            100.0,
            180.0,
            "First line\\nSecond line",
            12.0,
            [0, 0, 0],
            1.2,
        )
        .unwrap();
        assert_eq!(
            replace_page_text(&mut doc, 0, "Second", "Edited")
                .unwrap()
                .occurrences,
            1
        );

        insert_rgb_image_xobject(&mut doc, 0, 10.0, 10.0, 40.0, 40.0, 1, 1, &[255, 0, 0]).unwrap();
        insert_rgb_image_xobject(&mut doc, 0, 10.0, 10.0, 40.0, 40.0, 1, 1, &[0, 0, 255]).unwrap();
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let reopened = Document::load_mem(&bytes).unwrap();
        let page_number = *reopened.get_pages().keys().next().unwrap();
        assert!(
            reopened
                .extract_text(&[page_number])
                .unwrap()
                .contains("Edited line")
        );
        let images = extract_page_images(&reopened, 0).unwrap();
        assert_eq!(
            images.len(),
            1,
            "replacement should retain one named XObject"
        );
        assert_eq!(images[0].stream_bytes, [0, 0, 255]);
    }

    #[test]
    fn multiline_spans_crop_and_font_inspection_work() {
        let mut doc =
            Document::load_mem(&create_test_pdf("Editor APIs", &[("One", "Base")]).unwrap())
                .unwrap();
        insert_multiline_text_box(
            &mut doc,
            0,
            40.0,
            100.0,
            120.0,
            "A short line with wrapping words",
            12.0,
            [0, 0, 0],
            1.25,
        )
        .unwrap();
        let spans = extract_text_spans(&doc, 0).unwrap();
        assert!(spans.iter().any(|s| s.text.contains("A short")));
        assert!(spans.iter().all(|s| s.rect_pt[2] >= s.rect_pt[0]));
        set_page_crop_box(&mut doc, 0, [10.0, 20.0, 500.0, 700.0]).unwrap();
        assert!(
            doc.get_dictionary(*doc.get_pages().values().next().unwrap())
                .unwrap()
                .has(b"CropBox")
        );
        let fonts = inspect_page_fonts(&doc, 0).unwrap();
        assert!(fonts.fonts.iter().any(|f| f.subtype == "Type1"));
        assert!(!fonts.has_composite_font);
    }
}
