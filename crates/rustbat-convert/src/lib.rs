//! Document conversion, PDF merge/split, and raster export helpers.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};
use rustbat_pdf::PdfDocument;
use rustbat_render::PdfRenderer;

#[derive(Debug, thiserror::Error)]
pub enum ConvertError {
    #[error("PDF error: {0}")]
    Pdf(String),
    #[error("Render error: {0}")]
    Render(String),
    #[error("PNG encoding error: {0}")]
    Encode(String),
    #[error("Unsupported conversion format: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, ConvertError>;

/// Supported export formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Png,
    Text,
    Markdown,
}

/// Compression tradeoff for PDF stream optimization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompressionProfile {
    Standard,
    Aggressive,
}

/// Inclusive, zero-based page selection for Office exports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportRange {
    All,
    Range(usize, usize),
}

fn selected_pages(doc: &PdfDocument, range: ExportRange) -> Result<Vec<(usize, String)>> {
    let pages = doc
        .extract_all_text()
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let (start, end) = match range {
        ExportRange::All => (0, pages.len().saturating_sub(1)),
        ExportRange::Range(start, end) => (start, end),
    };
    if pages.is_empty() || start > end || start >= pages.len() {
        return Err(ConvertError::Pdf("Page range out of bounds".into()));
    }
    let count = end
        .min(pages.len() - 1)
        .saturating_sub(start)
        .saturating_add(1);
    Ok(pages
        .into_iter()
        .enumerate()
        .skip(start)
        .take(count)
        .collect())
}

fn excel_col(mut index: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, char::from(b'A' + (index % 26) as u8));
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    out
}

fn split_columns(line: &str) -> Option<Vec<&str>> {
    if line.contains('\t') {
        let cells: Vec<_> = line.split('\t').map(str::trim).collect();
        return (cells.len() > 1).then_some(cells);
    }
    let mut cells = Vec::new();
    let mut start = None;
    let mut chars = line.char_indices().peekable();
    let mut last_end = 0;
    while let Some((i, c)) = chars.next() {
        if c == ' ' {
            let run_start = i;
            let mut end = i + 1;
            while let Some(&(j, ' ')) = chars.peek() {
                chars.next();
                end = j + 1;
            }
            if end - run_start >= 2 {
                let left = line[last_end..run_start].trim();
                if !left.is_empty() {
                    cells.push(left);
                }
                last_end = end;
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    let _ = start;
    let tail = line[last_end..].trim();
    if !cells.is_empty() && !tail.is_empty() {
        cells.push(tail);
        Some(cells)
    } else {
        None
    }
}

fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c == '\u{0}' || (c < ' ' && c != '\n' && c != '\r' && c != '\t') => {
                out.push('\u{fffd}')
            }
            c => out.push(c),
        }
    }
    out
}

/// Export extracted text as semantic HTML5 with one section per PDF page.
pub fn export_html(doc: &PdfDocument) -> Result<String> {
    let pages = doc
        .extract_all_text()
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let mut out = String::from(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>PDF text export</title></head><body><main>\n",
    );
    for (i, text) in pages.iter().enumerate() {
        out.push_str(&format!("<section aria-labelledby=\"page-{}\"><h2 id=\"page-{}\">Page {}</h2><p>{}</p></section>\n", i + 1, i + 1, i + 1, xml_escape(text.trim()).replace('\n', "<br>\n")));
    }
    out.push_str("</main></body></html>\n");
    Ok(out)
}

/// Export a page as a standalone SVG containing its frame and extracted text.
pub fn export_svg(doc: &PdfDocument, page_index: usize) -> Result<String> {
    let text = doc
        .extract_page_text(page_index)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let page = doc
        .page_info(page_index)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}pt\" height=\"{}pt\" viewBox=\"0 0 {} {}\"><rect width=\"100%\" height=\"100%\" fill=\"white\"/><g font-family=\"sans-serif\" font-size=\"12\" fill=\"black\">",
        page.width_pt, page.height_pt, page.width_pt, page.height_pt
    );
    for (i, line) in text.lines().enumerate() {
        svg.push_str(&format!(
            "<text x=\"36\" y=\"{}\">{}</text>",
            48 + i * 18,
            xml_escape(line)
        ));
    }
    svg.push_str("</g></svg>");
    Ok(svg)
}

fn zip_stored<N: AsRef<str>>(entries: &[(N, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, content) in entries {
        let name = name.as_ref().as_bytes();
        let data = content.as_bytes();
        let crc = crc32(data);
        let offset = out.len() as u32;
        out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    let size = central.len() as u32;
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

/// Export a genuine text-based WordprocessingML document.
pub fn export_docx(doc: &PdfDocument) -> Result<Vec<u8>> {
    export_docx_range(doc, ExportRange::All)
}

/// Export selected pages as a text-based WordprocessingML document.
pub fn export_docx_range(doc: &PdfDocument, range: ExportRange) -> Result<Vec<u8>> {
    let pages = selected_pages(doc, range)?;
    let mut body = String::new();
    for (i, (page_index, page)) in pages.iter().enumerate() {
        for (j, line) in page.lines().enumerate() {
            if let Some(cells) = split_columns(line) {
                body.push_str("<w:tbl><w:tblPr/><w:tblGrid>");
                for _ in &cells {
                    body.push_str("<w:gridCol w:w=\"2400\"/>");
                }
                body.push_str("</w:tblGrid>");
                body.push_str("<w:tr>");
                for cell in cells {
                    body.push_str(&format!("<w:tc><w:tcPr/><w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>", xml_escape(cell)));
                }
                body.push_str("</w:tr></w:tbl>");
            } else {
                let style = if j == 0 { "Heading1" } else { "Normal" };
                body.push_str(&format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", xml_escape(line)));
            }
        }
        let info = doc
            .page_info(*page_index)
            .map_err(|e| ConvertError::Pdf(e.to_string()))?;
        let width = (info.width_pt * 20.0).round() as u32;
        let height = (info.height_pt * 20.0).round() as u32;
        if i + 1 < pages.len() {
            body.push_str(&format!("<w:p><w:pPr><w:sectPr><w:pgSz w:w=\"{width}\" w:h=\"{height}\"/></w:sectPr></w:pPr><w:r><w:br w:type=\"page\"/></w:r></w:p>"));
        }
    }
    let last_index = pages.last().unwrap().0;
    let info = doc
        .page_info(last_index)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let width = (info.width_pt * 20.0).round() as u32;
    let height = (info.height_pt * 20.0).round() as u32;
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"{width}\" w:h=\"{height}\"/></w:sectPr></w:body></w:document>"
    );
    let types = "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
    let document_rels = "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>";
    let styles = "<?xml version=\"1.0\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:outlineLvl w:val=\"0\"/></w:pPr></w:style></w:styles>";
    Ok(zip_stored(&[
        ("[Content_Types].xml", types.into()),
        ("_rels/.rels", rels.into()),
        ("word/document.xml", document),
        ("word/_rels/document.xml.rels", document_rels.into()),
        ("word/styles.xml", styles.into()),
    ]))
}

/// Export extracted page text as rows and cells in a genuine SpreadsheetML workbook.
pub fn export_xlsx(doc: &PdfDocument) -> Result<Vec<u8>> {
    export_xlsx_range(doc, ExportRange::All)
}

/// Export selected pages as a SpreadsheetML workbook, placing detected columns in cells.
pub fn export_xlsx_range(doc: &PdfDocument, range: ExportRange) -> Result<Vec<u8>> {
    let pages = selected_pages(doc, range)?;
    let mut rows = String::new();
    for (i, (_, page)) in pages.iter().enumerate() {
        for line in page.lines() {
            let columns = split_columns(line).unwrap_or_else(|| vec![line.trim()]);
            rows.push_str(&format!("<row r=\"{}\">", i + 1));
            for (col, value) in columns.iter().enumerate() {
                if value.parse::<f64>().is_ok() {
                    rows.push_str(&format!(
                        "<c r=\"{}{}\" t=\"n\"><v>{}</v></c>",
                        excel_col(col),
                        i + 1,
                        value
                    ));
                } else {
                    rows.push_str(&format!(
                        "<c r=\"{}{}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                        excel_col(col),
                        i + 1,
                        xml_escape(value)
                    ));
                }
            }
            rows.push_str("</row>");
        }
    }
    let types = "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>";
    let wb = "<?xml version=\"1.0\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"Extracted Text\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>";
    let wr = "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>";
    let sheet = format!(
        "<?xml version=\"1.0\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{rows}</sheetData></worksheet>"
    );
    Ok(zip_stored(&[
        ("[Content_Types].xml", types.into()),
        ("_rels/.rels", rels.into()),
        ("xl/workbook.xml", wb.into()),
        ("xl/_rels/workbook.xml.rels", wr.into()),
        ("xl/worksheets/sheet1.xml", sheet),
    ]))
}

/// Export one worksheet per PDF page.
pub fn export_xlsx_multisheet(doc: &PdfDocument, range: ExportRange) -> Result<Vec<u8>> {
    let pages = selected_pages(doc, range)?;
    let mut entries = vec![
        ("[Content_Types].xml".to_owned(), String::new()),
        ("_rels/.rels".to_owned(), "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>".to_owned()),
    ];
    let mut types = String::from(
        "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>",
    );
    let mut sheets = String::new();
    let mut rels = String::from(
        "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for (i, (_, page)) in pages.iter().enumerate() {
        let n = i + 1;
        sheets.push_str(&format!(
            "<sheet name=\"Page {n}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>"
        ));
        rels.push_str(&format!("<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>"));
        types.push_str(&format!("<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"));
        let mut rows = String::new();
        for (ri, line) in page.lines().enumerate() {
            let row = ri + 1;
            rows.push_str(&format!("<row r=\"{row}\">"));
            for (col, value) in split_columns(line)
                .unwrap_or_else(|| vec![line.trim()])
                .iter()
                .enumerate()
            {
                let cell = format!("{}{row}", excel_col(col));
                if value.parse::<f64>().is_ok() {
                    rows.push_str(&format!("<c r=\"{cell}\" t=\"n\"><v>{value}</v></c>"));
                } else {
                    rows.push_str(&format!(
                        "<c r=\"{cell}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                        xml_escape(value)
                    ));
                }
            }
            rows.push_str("</row>");
        }
        entries.push((format!("xl/worksheets/sheet{n}.xml"), format!("<?xml version=\"1.0\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{rows}</sheetData></worksheet>")));
    }
    types.push_str("</Types>");
    rels.push_str("</Relationships>");
    entries[0].1 = types;
    entries.push(("xl/workbook.xml".into(), format!("<?xml version=\"1.0\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{sheets}</sheets></workbook>")));
    entries.push(("xl/_rels/workbook.xml.rels".into(), rels));
    Ok(zip_stored(&entries))
}

fn pdf_from_text(title: &str, text: &str) -> Result<Vec<u8>> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let mut page_ids = Vec::new();
    for page_text in text.split('\u{c}') {
        let mut ops = vec![
            lopdf::content::Operation::new("BT", vec![]),
            lopdf::content::Operation::new("Tf", vec![Object::Name(b"F1".to_vec()), 12.into()]),
            lopdf::content::Operation::new("Td", vec![50.into(), 740.into()]),
        ];
        for (i, line) in page_text.lines().enumerate() {
            if i > 0 {
                ops.push(lopdf::content::Operation::new(
                    "Td",
                    vec![0.into(), (-16).into()],
                ));
            }
            let safe: String = line
                .chars()
                .map(|c| {
                    if c.is_ascii() && !c.is_control() {
                        c
                    } else {
                        '?'
                    }
                })
                .collect();
            ops.push(lopdf::content::Operation::new(
                "Tj",
                vec![Object::string_literal(safe)],
            ));
        }
        ops.push(lopdf::content::Operation::new("ET", vec![]));
        let stream = doc.add_object(lopdf::Stream::new(
            dictionary! {},
            lopdf::content::Content { operations: ops }
                .encode()
                .map_err(|e| ConvertError::Pdf(e.to_string()))?,
        ));
        let id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => Object::Reference(pages_id), "MediaBox" => vec![0.into(),0.into(),612.into(),792.into()], "Resources" => dictionary! { "Font" => dictionary! { "F1" => Object::Reference(font_id) } }, "Contents" => Object::Reference(stream) });
        page_ids.push(id);
    }
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => page_ids.iter().copied().map(Object::Reference).collect::<Vec<_>>(), "Count" => page_ids.len() as i64 }));
    let catalog =
        doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => Object::Reference(pages_id) });
    doc.trailer.set("Root", Object::Reference(catalog));
    let info_id = doc.add_object(dictionary! { "Title" => Object::string_literal(title) });
    doc.trailer.set("Info", Object::Reference(info_id));
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    Ok(out)
}

/// Import plain text as a valid PDF.
pub fn import_txt_to_pdf(title: &str, text: &str) -> Result<Vec<u8>> {
    pdf_from_text(title, text)
}

/// Import Markdown source as a valid PDF, preserving its readable source text.
pub fn import_markdown_to_pdf(title: &str, md: &str) -> Result<Vec<u8>> {
    pdf_from_text(title, md)
}

fn decode_xml_text(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
/// Import a stored (uncompressed) DOCX package by extracting Word text runs.
pub fn import_docx_to_pdf(docx_bytes: &[u8]) -> Result<Vec<u8>> {
    let mut pos = 0usize;
    let mut xml = None;
    while docx_bytes.get(pos..pos + 4) == Some(&0x04034b50u32.to_le_bytes()) {
        if docx_bytes.len().saturating_sub(pos) < 30 {
            return Err(ConvertError::Unsupported(
                "Truncated DOCX ZIP header".into(),
            ));
        }
        let method = u16::from_le_bytes(docx_bytes[pos + 8..pos + 10].try_into().unwrap());
        let size = u32::from_le_bytes(docx_bytes[pos + 18..pos + 22].try_into().unwrap()) as usize;
        let name_len =
            u16::from_le_bytes(docx_bytes[pos + 26..pos + 28].try_into().unwrap()) as usize;
        let extra = u16::from_le_bytes(docx_bytes[pos + 28..pos + 30].try_into().unwrap()) as usize;
        let start = pos + 30 + name_len + extra;
        if start > docx_bytes.len() || size > docx_bytes.len() - start {
            return Err(ConvertError::Unsupported("Truncated DOCX ZIP entry".into()));
        }
        let name = std::str::from_utf8(&docx_bytes[pos + 30..pos + 30 + name_len]).unwrap_or("");
        if name == "word/document.xml" && method == 0 {
            xml = Some(
                std::str::from_utf8(&docx_bytes[start..start + size])
                    .map_err(|e| ConvertError::Unsupported(e.to_string()))?
                    .to_owned(),
            );
        }
        pos = start + size;
    }
    let xml = xml
        .ok_or_else(|| ConvertError::Unsupported("DOCX has no stored word/document.xml".into()))?;
    let mut text = String::new();
    let mut in_text = false;
    let mut at = 0;
    while let Some(open) = xml[at..].find('<') {
        let open = at + open;
        if in_text {
            text.push_str(&decode_xml_text(&xml[at..open]));
        }
        let Some(end_rel) = xml[open..].find('>') else {
            break;
        };
        let tag = &xml[open + 1..open + end_rel];
        if tag.starts_with("w:t") {
            in_text = true;
        } else if tag.starts_with("/w:t") {
            in_text = false;
        } else if tag.starts_with("/w:p") {
            text.push('\n');
        } else if tag.starts_with("w:br") && tag.contains("type=\"page\"") {
            text.push('\u{c}');
        }
        at = open + end_rel + 1;
    }
    pdf_from_text("Imported DOCX", &text)
}

/// Export one text-based PresentationML slide per PDF page.
pub fn export_pptx(doc: &PdfDocument) -> Result<Vec<u8>> {
    export_pptx_range(doc, ExportRange::All)
}

/// Export selected PDF pages as slides in a text-based PresentationML document.
pub fn export_pptx_range(doc: &PdfDocument, range: ExportRange) -> Result<Vec<u8>> {
    let pages = selected_pages(doc, range)?;
    let mut entries: Vec<(String, String)> = vec![];
    let mut types = String::from(
        "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>",
    );
    let mut ids = String::new();
    let mut presrels = String::from(
        "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    entries.push(("[Content_Types].xml".into(), String::new()));
    entries.push(("_rels/.rels".into(),"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>".into()));
    for (i, (_, page)) in pages.iter().enumerate() {
        let n = i + 1;
        types.push_str(&format!("<Override PartName=\"/ppt/slides/slide{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"));
        ids.push_str(&format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 255 + n, n));
        presrels.push_str(&format!("<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{n}.xml\"/>",));
        let mut shapes = String::new();
        for (j, line) in page.lines().enumerate() {
            shapes.push_str(&format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{}\" name=\"Text {}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p></p:txBody></p:sp>",j+3,j+1,xml_escape(line)));
        }
        let slide = format!(
            "<?xml version=\"1.0\"?><p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Page {n}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Page {n}</a:t></a:r></a:p></p:txBody></p:sp>{shapes}</p:spTree></p:cSld></p:sld>"
        );
        entries.push((format!("ppt/slides/slide{n}.xml"), slide));
        entries.push((format!("ppt/slides/_rels/slide{n}.xml.rels"), "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/></Relationships>".into()));
    }
    let presentation = format!(
        "<?xml version=\"1.0\"?><p:presentation xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rIdMaster\"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx=\"9144000\" cy=\"6858000\"/></p:presentation>"
    );
    types.push_str("<Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>");
    presrels.push_str("<Relationship Id=\"rIdMaster\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>");
    entries.push(("ppt/slideMasters/slideMaster1.xml".into(), "<?xml version=\"1.0\"?><p:sldMaster xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/></p:sldMaster>".into()));
    entries.push(("ppt/slideMasters/_rels/slideMaster1.xml.rels".into(), "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/></Relationships>".into()));
    entries.push(("ppt/slideLayouts/slideLayout1.xml".into(), "<?xml version=\"1.0\"?><p:sldLayout xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\"><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>".into()));
    entries.push(("ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(), "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>".into()));
    entries.push(("ppt/theme/theme1.xml".into(), "<?xml version=\"1.0\"?><a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"RustBat\"><a:themeElements><a:clrScheme name=\"RustBat\"><a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"1F1F1F\"/></a:dk2><a:lt2><a:srgbClr val=\"F2F2F2\"/></a:lt2><a:accent1><a:srgbClr val=\"4472C4\"/></a:accent1><a:accent2><a:srgbClr val=\"ED7D31\"/></a:accent2><a:accent3><a:srgbClr val=\"A5A5A5\"/></a:accent3><a:accent4><a:srgbClr val=\"FFC000\"/></a:accent4><a:accent5><a:srgbClr val=\"5B9BD5\"/></a:accent5><a:accent6><a:srgbClr val=\"70AD47\"/></a:accent6><a:hlink><a:srgbClr val=\"0563C1\"/></a:hlink><a:folHlink><a:srgbClr val=\"954F72\"/></a:folHlink></a:clrScheme><a:fontScheme name=\"RustBat\"><a:majorFont><a:latin typeface=\"Arial\"/></a:majorFont><a:minorFont><a:latin typeface=\"Arial\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"RustBat\"><a:fillStyleLst/><a:lnStyleLst/><a:effectStyleLst/><a:bgFillStyleLst/></a:fmtScheme></a:themeElements></a:theme>".into()));
    types.push_str("</Types>");
    presrels.push_str("</Relationships>");
    entries[0].1 = types;
    entries.push(("ppt/presentation.xml".into(), presentation));
    entries.push(("ppt/_rels/presentation.xml.rels".into(), presrels));
    Ok(zip_stored(&entries))
}

/// Render a 0-based PDF page to PNG bytes at the given DPI scale (1.0 = 72 DPI).
pub fn export_page_png(
    pdf_bytes: Arc<Vec<u8>>,
    page_index: usize,
    scale: f32,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let rendered = PdfRenderer::render_page(pdf_bytes, page_index, scale, cancel)
        .map_err(|e| ConvertError::Render(e.to_string()))?;
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, rendered.width, rendered.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc
        .write_header()
        .map_err(|e| ConvertError::Encode(e.to_string()))?;
    writer
        .write_image_data(&rendered.rgba)
        .map_err(|e| ConvertError::Encode(e.to_string()))?;
    drop(writer);
    Ok(out)
}

/// Export all pages as plain text separated by form feeds.
pub fn export_plain_text(doc: &PdfDocument) -> Result<String> {
    let pages = doc
        .extract_all_text()
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    Ok(pages.join("\n\x0C\n"))
}

/// Export all pages as structured Markdown headings + extracted text.
pub fn export_markdown(doc: &PdfDocument) -> Result<String> {
    let pages = doc
        .extract_all_text()
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let mut out = String::new();
    for (i, text) in pages.iter().enumerate() {
        out.push_str(&format!("## Page {}\n\n{}\n\n", i + 1, text.trim()));
    }
    Ok(out)
}

/// Extract a 0-based inclusive page range into a new standalone PDF buffer.
pub fn split_pdf_range(bytes: &[u8], start_idx: usize, end_idx: usize) -> Result<Vec<u8>> {
    let mut doc = Document::load_mem(bytes).map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let total = doc.get_pages().len();
    if total == 0 || start_idx >= total {
        return Err(ConvertError::Pdf("Page range out of bounds".into()));
    }
    let end = end_idx.min(total - 1);
    let delete: Vec<u32> = (1..=total as u32)
        .filter(|&p| {
            let idx = (p - 1) as usize;
            idx < start_idx || idx > end
        })
        .collect();
    if !delete.is_empty() {
        doc.delete_pages(&delete);
    }
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    Ok(out)
}

/// Merge multiple PDF byte buffers in order into a single PDF document.
pub fn merge_pdfs(inputs: &[Vec<u8>]) -> Result<Vec<u8>> {
    if inputs.is_empty() {
        return Err(ConvertError::Pdf("No input PDFs supplied".into()));
    }
    if inputs.len() == 1 {
        return Ok(inputs[0].clone());
    }

    let mut merged = Document::with_version("1.5");
    let mut max_id = 1u32;
    let mut ordered_pages: Vec<(ObjectId, Object)> = Vec::new();
    let mut objects: BTreeMap<ObjectId, Object> = BTreeMap::new();

    for bytes in inputs {
        let mut doc = Document::load_mem(bytes).map_err(|e| ConvertError::Pdf(e.to_string()))?;
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;
        let root = doc
            .catalog()
            .and_then(|catalog| catalog.get(b"Pages"))
            .and_then(Object::as_reference)
            .map_err(|e| ConvertError::Pdf(e.to_string()))?;
        let mut inherited = dictionary! {};
        collect_pages_in_order(&doc, root, &mut inherited, &mut ordered_pages)?;
        objects.extend(doc.objects);
    }

    merged.objects = objects;
    merged.max_id = max_id.saturating_sub(1);
    let pages_id = merged.new_object_id();
    let mut kids = Vec::with_capacity(ordered_pages.len());
    for (page_id, mut page_obj) in ordered_pages {
        if let Ok(dict) = page_obj.as_dict_mut() {
            dict.set("Parent", pages_id);
        }
        merged.objects.insert(page_id, page_obj);
        kids.push(Object::Reference(page_id));
    }

    let page_count = kids.len() as i64;
    merged.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => page_count,
        }),
    );
    let catalog_id = merged.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    merged.trailer.set("Root", catalog_id);

    let mut out = Vec::new();
    merged
        .save_to(&mut out)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    Ok(out)
}

fn collect_pages_in_order(
    doc: &Document,
    node_id: ObjectId,
    inherited: &mut Dictionary,
    pages: &mut Vec<(ObjectId, Object)>,
) -> Result<()> {
    let node = doc
        .get_object(node_id)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let dict = node
        .as_dict()
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let mut child_inherited = inherited.clone();
    for key in [b"Resources".as_slice(), b"MediaBox".as_slice()] {
        if let Ok(value) = dict.get(key) {
            child_inherited.set(key, value.clone());
        }
    }
    if dict.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Page") {
        let mut page = node.clone();
        if let Ok(page_dict) = page.as_dict_mut() {
            for key in [b"Resources".as_slice(), b"MediaBox".as_slice()] {
                if page_dict.get(key).is_err()
                    && let Ok(value) = child_inherited.get(key)
                {
                    page_dict.set(key, value.clone());
                }
            }
        }
        pages.push((node_id, page));
        return Ok(());
    }
    let kids = dict
        .get(b"Kids")
        .and_then(Object::as_array)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    for kid in kids {
        let child_id = kid
            .as_reference()
            .map_err(|e| ConvertError::Pdf(e.to_string()))?;
        collect_pages_in_order(doc, child_id, &mut child_inherited, pages)?;
    }
    Ok(())
}

/// Optimize a PDF losslessly by compressing uncompressed streams and pruning unused objects.
pub fn compress_pdf(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut doc = Document::load_mem(bytes).map_err(|e| ConvertError::Pdf(e.to_string()))?;
    doc.compress();
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    Ok(out)
}

/// Optimize PDF streams using the selected lossless profile.
pub fn compress_pdf_with_profile(bytes: &[u8], profile: CompressionProfile) -> Result<Vec<u8>> {
    let mut doc = Document::load_mem(bytes).map_err(|e| ConvertError::Pdf(e.to_string()))?;
    doc.compress();
    if profile == CompressionProfile::Aggressive {
        doc.prune_objects();
    }
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    Ok(out)
}

/// Summary of differences between two PDF documents' extracted text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentDiff {
    pub left_pages: usize,
    pub right_pages: usize,
    pub changed_pages: Vec<usize>,
}

/// Compare two PDF documents page-by-page using extracted plain text.
pub fn compare_documents(left: &PdfDocument, right: &PdfDocument) -> Result<DocumentDiff> {
    let lt = left
        .extract_all_text()
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let rt = right
        .extract_all_text()
        .map_err(|e| ConvertError::Pdf(e.to_string()))?;
    let max_len = lt.len().max(rt.len());
    let mut changed_pages = Vec::new();
    for i in 0..max_len {
        let a = lt.get(i).map(String::as_str).unwrap_or("");
        let b = rt.get(i).map(String::as_str).unwrap_or("");
        if a.trim() != b.trim() {
            changed_pages.push(i);
        }
    }
    Ok(DocumentDiff {
        left_pages: lt.len(),
        right_pages: rt.len(),
        changed_pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbat_pdf::create_test_pdf;

    fn zip_contents(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut pos = 0;
        let mut result = Vec::new();
        while zip.get(pos..pos + 4) == Some(&0x04034b50u32.to_le_bytes()) {
            let crc = u32::from_le_bytes(zip[pos + 14..pos + 18].try_into().unwrap());
            let size = u32::from_le_bytes(zip[pos + 18..pos + 22].try_into().unwrap()) as usize;
            let name_len = u16::from_le_bytes(zip[pos + 26..pos + 28].try_into().unwrap()) as usize;
            let extra_len =
                u16::from_le_bytes(zip[pos + 28..pos + 30].try_into().unwrap()) as usize;
            let name_start = pos + 30;
            let name = String::from_utf8(zip[name_start..name_start + name_len].to_vec()).unwrap();
            let data_start = name_start + name_len + extra_len;
            let data = zip[data_start..data_start + size].to_vec();
            assert_eq!(crc32(&data), crc);
            result.push((name, data));
            pos = data_start + size;
        }
        assert_eq!(
            zip.get(pos..pos + 4),
            Some(0x02014b50u32.to_le_bytes().as_slice())
        );
        let eocd = zip
            .windows(4)
            .rposition(|w| w == 0x06054b50u32.to_le_bytes())
            .unwrap();
        let count = u16::from_le_bytes(zip[eocd + 10..eocd + 12].try_into().unwrap()) as usize;
        assert_eq!(count, result.len());
        let central_offset =
            u32::from_le_bytes(zip[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        assert_eq!(central_offset, pos);
        result
    }

    fn well_formed_xml(xml: &str) -> bool {
        let mut stack: Vec<String> = Vec::new();
        for token in xml.split('<').skip(1) {
            let Some(end) = token.find('>') else {
                return false;
            };
            let tag = token[..end].trim();
            if tag.starts_with('?') || tag.starts_with('!') {
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                if stack.pop().as_deref() != Some(name.trim()) {
                    return false;
                }
            } else if !tag.ends_with('/') {
                let name = tag.split_whitespace().next().unwrap_or("");
                stack.push(name.to_owned());
            }
        }
        stack.is_empty()
    }

    #[test]
    fn exports_semantic_html_and_standalone_svg_with_escaped_text() {
        let bytes = create_test_pdf("Export", &[("Head <One>", "Text & detail")]).unwrap();
        let doc = PdfDocument::from_bytes(bytes, None).unwrap();
        let html = export_html(&doc).unwrap();
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<section"));
        assert!(html.contains("&lt;"));
        assert!(html.contains("&amp;"));
        let svg = export_svg(&doc, 0).unwrap();
        assert!(well_formed_xml(&svg));
        assert!(svg.contains("<rect"));
        assert!(svg.contains("Text &amp; detail"));
    }

    #[test]
    fn ooxml_exports_have_valid_stored_zip_entries_crc_and_text() {
        let bytes = create_test_pdf(
            "Office",
            &[("First Heading", "Alpha & beta"), ("Second", "Gamma")],
        )
        .unwrap();
        let doc = PdfDocument::from_bytes(bytes, None).unwrap();
        let docx = zip_contents(&export_docx(&doc).unwrap());
        let xlsx = zip_contents(&export_xlsx(&doc).unwrap());
        let pptx = zip_contents(&export_pptx(&doc).unwrap());
        for package in [&docx, &xlsx, &pptx] {
            for (name, data) in package {
                if name.ends_with(".xml") || name.ends_with(".rels") {
                    assert!(
                        well_formed_xml(std::str::from_utf8(data).unwrap()),
                        "malformed {name}"
                    );
                }
            }
        }
        let find = |parts: &[(String, Vec<u8>)], name: &str| {
            String::from_utf8(
                parts
                    .iter()
                    .find(|(n, _)| n == name)
                    .unwrap_or_else(|| {
                        panic!(
                            "missing {name}; entries: {:?}",
                            parts.iter().map(|(n, _)| n).collect::<Vec<_>>()
                        )
                    })
                    .1
                    .clone(),
            )
            .unwrap()
        };
        let word = find(&docx, "word/document.xml");
        assert!(word.contains("First Heading"));
        assert!(word.contains("Alpha &amp; beta"));
        assert!(word.contains("Heading1"));
        assert!(find(&docx, "word/styles.xml").contains("Heading1"));
        assert!(find(&xlsx, "xl/workbook.xml").contains("Extracted Text"));
        assert!(find(&xlsx, "xl/worksheets/sheet1.xml").contains("Alpha &amp; beta"));
        assert!(find(&pptx, "ppt/slides/slide1.xml").contains("First Heading"));
        assert!(find(&pptx, "ppt/slides/slide2.xml").contains("Gamma"));
        assert!(find(&docx, "word/_rels/document.xml.rels").contains("styles.xml"));
        assert!(find(&pptx, "ppt/_rels/presentation.xml.rels").contains("slideMaster"));
        assert!(find(&pptx, "ppt/slides/_rels/slide1.xml.rels").contains("slideLayout"));
    }

    #[test]
    fn multisheet_xlsx_and_pptx_preserve_escaped_text_and_layout_links() {
        let bytes = import_txt_to_pdf(
            "Office package edge",
            "First <page> & value\u{c}Second \"page\" & value",
        )
        .unwrap();
        let doc = PdfDocument::from_bytes(bytes, None).unwrap();
        let find = |parts: &[(String, Vec<u8>)], name: &str| {
            String::from_utf8(parts.iter().find(|(n, _)| n == name).unwrap().1.clone()).unwrap()
        };

        let xlsx = zip_contents(&export_xlsx_multisheet(&doc, ExportRange::All).unwrap());
        let workbook = find(&xlsx, "xl/workbook.xml");
        let workbook_rels = find(&xlsx, "xl/_rels/workbook.xml.rels");
        let first_sheet = find(&xlsx, "xl/worksheets/sheet1.xml");
        let second_sheet = find(&xlsx, "xl/worksheets/sheet2.xml");
        assert!(well_formed_xml(&workbook));
        assert!(well_formed_xml(&workbook_rels));
        assert!(well_formed_xml(&first_sheet));
        assert!(well_formed_xml(&second_sheet));
        assert!(workbook.contains("name=\"Page 1\"") && workbook.contains("name=\"Page 2\""));
        assert!(workbook_rels.contains("worksheets/sheet1.xml"));
        assert!(workbook_rels.contains("worksheets/sheet2.xml"));
        assert!(first_sheet.contains("First &lt;page&gt; &amp; value"));
        assert!(second_sheet.contains("Second &quot;page&quot; &amp; value"));

        let pptx = zip_contents(&export_pptx(&doc).unwrap());
        let presentation = find(&pptx, "ppt/presentation.xml");
        let presentation_rels = find(&pptx, "ppt/_rels/presentation.xml.rels");
        let first_slide = find(&pptx, "ppt/slides/slide1.xml");
        let second_slide = find(&pptx, "ppt/slides/slide2.xml");
        assert!(well_formed_xml(&presentation));
        assert!(well_formed_xml(&presentation_rels));
        assert!(well_formed_xml(&first_slide));
        assert!(well_formed_xml(&second_slide));
        assert!(first_slide.contains("First &lt;page&gt; &amp; value"));
        assert!(second_slide.contains("Second &quot;page&quot; &amp; value"));
        for n in [1, 2] {
            let rel = find(&pptx, &format!("ppt/slides/_rels/slide{n}.xml.rels"));
            assert!(well_formed_xml(&rel));
            assert!(rel.contains("../slideLayouts/slideLayout1.xml"));
        }
        let layout = find(&pptx, "ppt/slideLayouts/slideLayout1.xml");
        assert!(well_formed_xml(&layout));
        assert!(layout.contains("type=\"blank\""));
    }

    #[test]
    fn exporters_escape_xml_text_and_keep_empty_pages_well_formed() {
        let bytes = import_txt_to_pdf("Escaping", "<&> \"quoted\" 'apostrophe'").unwrap();
        let doc = PdfDocument::from_bytes(bytes, None).unwrap();
        let html = export_html(&doc).unwrap();
        assert!(
            html.contains("&lt;")
                && html.contains("&amp;")
                && html.contains("&gt;")
                && html.contains("&quot;"),
            "{html}"
        );
        assert_eq!(xml_escape("<&>\"'"), "&lt;&amp;&gt;&quot;&apos;");
        let svg = export_svg(&doc, 0).unwrap();
        assert!(well_formed_xml(&svg));
        assert!(svg.contains("&quot;quoted&quot;"));
        for package in [
            zip_contents(&export_docx(&doc).unwrap()),
            zip_contents(&export_xlsx(&doc).unwrap()),
            zip_contents(&export_xlsx_multisheet(&doc, ExportRange::All).unwrap()),
            zip_contents(&export_pptx(&doc).unwrap()),
        ] {
            for (name, data) in package {
                if name.ends_with(".xml") || name.ends_with(".rels") {
                    assert!(
                        well_formed_xml(std::str::from_utf8(&data).unwrap()),
                        "malformed {name}"
                    );
                }
            }
        }
        let xlsx = zip_contents(&export_xlsx(&doc).unwrap());
        let sheet = String::from_utf8(
            xlsx.iter()
                .find(|(n, _)| n == "xl/worksheets/sheet1.xml")
                .unwrap()
                .1
                .clone(),
        )
        .unwrap();
        assert!(sheet.contains("&lt;&amp;&gt; &quot;quoted&quot;"));
    }

    #[test]
    fn ooxml_range_dimensions_and_detected_table_cells_are_emitted() {
        let bytes = create_test_pdf(
            "Range",
            &[
                ("First", "left\tright"),
                ("Second", "A  B"),
                ("Third", "last"),
            ],
        )
        .unwrap();
        let doc = PdfDocument::from_bytes(bytes, None).unwrap();
        assert_eq!(split_columns("left\tright"), Some(vec!["left", "right"]));
        assert_eq!(split_columns("A  B"), Some(vec!["A", "B"]));
        let docx = zip_contents(&export_docx_range(&doc, ExportRange::Range(1, 1)).unwrap());
        let xlsx = zip_contents(&export_xlsx_range(&doc, ExportRange::Range(1, 1)).unwrap());
        let pptx = zip_contents(&export_pptx_range(&doc, ExportRange::Range(2, 2)).unwrap());
        let find = |parts: &[(String, Vec<u8>)], name: &str| {
            String::from_utf8(parts.iter().find(|(n, _)| n == name).unwrap().1.clone()).unwrap()
        };
        let word = find(&docx, "word/document.xml");
        assert!(word.contains("w:tbl"));
        assert!(word.contains("w:pgSz"));
        assert!(word.contains("Second"));
        let sheet = find(&xlsx, "xl/worksheets/sheet1.xml");
        assert!(sheet.contains("A1"));
        assert!(sheet.contains("B1"));
        assert!(find(&pptx, "ppt/slides/slide1.xml").contains("Third"));
        assert!(!pptx.iter().any(|(name, _)| name == "ppt/slides/slide2.xml"));
    }

    #[test]
    fn pdf_docx_pdf_round_trip_preserves_extracted_text() {
        let original = import_txt_to_pdf("Round trip", "Round trip text survives").unwrap();
        let source = PdfDocument::from_bytes(original, None).unwrap();
        let docx = export_docx(&source).unwrap();
        let returned = import_docx_to_pdf(&docx).unwrap();
        let result = PdfDocument::from_bytes(returned, None).unwrap();
        assert_eq!(
            source.extract_all_text().unwrap(),
            result.extract_all_text().unwrap()
        );
    }

    #[test]
    fn docx_round_trip_keeps_paragraphs_across_multiple_pages() {
        let original = import_txt_to_pdf(
            "Pages",
            "first paragraph\nsecond paragraph\u{c}third page paragraph\nfourth paragraph",
        )
        .unwrap();
        let source = PdfDocument::from_bytes(original, None).unwrap();
        let docx = export_docx(&source).unwrap();
        let returned = import_docx_to_pdf(&docx).unwrap();
        let result = PdfDocument::from_bytes(returned, None).unwrap();
        let text = result.extract_all_text().unwrap();
        assert_eq!(text.len(), 2);
        assert!(text[0].contains("first paragraph"));
        assert!(text[0].contains("second paragraph"));
        assert!(text[1].contains("third page paragraph"));
        assert!(text[1].contains("fourth paragraph"));
    }

    #[test]
    fn multi_page_docx_escapes_xml_text_on_each_page() {
        let original = import_txt_to_pdf(
            "Escaped pages",
            "First <page> & text\u{c}Second \"page\" & text",
        )
        .unwrap();
        let source = PdfDocument::from_bytes(original, None).unwrap();
        let parts = zip_contents(&export_docx(&source).unwrap());
        let xml = String::from_utf8(
            parts
                .iter()
                .find(|(name, _)| name == "word/document.xml")
                .unwrap()
                .1
                .clone(),
        )
        .unwrap();
        assert!(well_formed_xml(&xml));
        assert!(xml.contains("First &lt;page&gt; &amp; text"));
        assert!(xml.contains("Second &quot;page&quot; &amp; text"));
        assert!(xml.contains("w:type=\"page\""));
    }

    #[test]
    fn compression_profiles_preserve_pdf_text_and_pages() {
        let bytes =
            create_test_pdf("Compression", &[("A", "preserve this"), ("B", "and this")]).unwrap();
        for profile in [CompressionProfile::Standard, CompressionProfile::Aggressive] {
            let packed = compress_pdf_with_profile(&bytes, profile).unwrap();
            let doc = PdfDocument::from_bytes(packed, None).unwrap();
            assert_eq!(doc.page_count(), 2);
            assert!(doc.extract_page_text(0).unwrap().contains("preserve this"));
        }
    }

    #[test]
    fn exports_markdown_and_splits_pdf() {
        let bytes = create_test_pdf(
            "Convert Test",
            &[
                ("Alpha", "First page"),
                ("Beta", "Second page"),
                ("Gamma", "Third page"),
            ],
        )
        .unwrap();
        let doc = PdfDocument::from_bytes(bytes.clone(), None).unwrap();
        let md = export_markdown(&doc).unwrap();
        assert!(md.contains("## Page 1"));
        assert!(md.contains("Alpha"));

        let split = split_pdf_range(&bytes, 1, 1).unwrap();
        let split_doc = PdfDocument::from_bytes(split, None).unwrap();
        assert_eq!(split_doc.page_count(), 1);
    }

    #[test]
    fn renders_generated_pdf_page_to_valid_png() {
        let bytes =
            create_test_pdf("Render E2E", &[("Hello RustBat", "Pure Rust PDF -> PNG")]).unwrap();
        let cancel = AtomicBool::new(false);
        let png_bytes = export_page_png(Arc::new(bytes), 0, 1.0, &cancel).unwrap();
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png_bytes.len() > 200);
    }

    #[test]
    fn merges_compresses_and_compares_pdfs() {
        let a = create_test_pdf("Doc A", &[("A1", "Alpha text")]).unwrap();
        let b = create_test_pdf("Doc B", &[("B1", "Beta text"), ("B2", "Gamma text")]).unwrap();
        let merged = merge_pdfs(&[a.clone(), b.clone()]).unwrap();
        let merged_doc = PdfDocument::from_bytes(merged.clone(), None).unwrap();
        assert_eq!(merged_doc.page_count(), 3);

        let compressed = compress_pdf(&merged).unwrap();
        assert!(!compressed.is_empty());
        assert_eq!(
            PdfDocument::from_bytes(compressed, None)
                .unwrap()
                .page_count(),
            3
        );

        let da = PdfDocument::from_bytes(a, None).unwrap();
        let db = PdfDocument::from_bytes(b, None).unwrap();
        let diff = compare_documents(&da, &db).unwrap();
        assert_eq!(diff.changed_pages, vec![0, 1]);
    }

    #[test]
    fn merge_preserves_page_tree_kids_order_over_object_numbers() {
        let bytes = create_test_pdf(
            "Kids order",
            &[
                ("Page A", "first logical page"),
                ("Page B", "second logical page"),
            ],
        )
        .unwrap();
        let mut source = Document::load_mem(&bytes).unwrap();
        let pages_id = source
            .catalog()
            .unwrap()
            .get(b"Pages")
            .unwrap()
            .as_reference()
            .unwrap();
        let kids = source
            .get_object_mut(pages_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .get_mut(b"Kids")
            .unwrap()
            .as_array_mut()
            .unwrap();
        kids.reverse();
        let source_kids: Vec<ObjectId> =
            kids.iter().map(|kid| kid.as_reference().unwrap()).collect();
        assert!(source_kids[0].0 > source_kids[1].0);
        let mut walked = Vec::new();
        collect_pages_in_order(&source, pages_id, &mut dictionary! {}, &mut walked).unwrap();
        assert_eq!(
            walked.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            source_kids
        );
        let mut reordered = Vec::new();
        source.save_to(&mut reordered).unwrap();

        let merged = merge_pdfs(&[reordered, bytes]).unwrap();
        let raw = Document::load_mem(&merged).unwrap();
        let root_pages = raw
            .catalog()
            .unwrap()
            .get(b"Pages")
            .unwrap()
            .as_reference()
            .unwrap();
        let merged_kids = raw
            .get_object(root_pages)
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"Kids")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(merged_kids.len(), 4);
        assert_ne!(
            merged_kids[0].as_reference().unwrap(),
            merged_kids[1].as_reference().unwrap()
        );
    }
}
