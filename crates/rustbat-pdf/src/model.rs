//! Serializable document metadata and structural summaries.

use serde::{Deserialize, Serialize};

/// Basic metadata extracted from a PDF Info dictionary and trailer.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PdfMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub pdf_version: String,
    pub page_count: usize,
    pub encrypted: bool,
    pub file_size_bytes: u64,
}

/// Geometry and rotation of a single PDF page.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PageInfo {
    pub index: usize,
    pub width_pt: f32,
    pub height_pt: f32,
    pub rotation_deg: u16,
}

/// Node in a PDF document outline (bookmarks tree).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutlineItem {
    pub title: String,
    pub page_index: Option<usize>,
    pub children: Vec<OutlineItem>,
}

/// Summary of an embedded file attachment.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AttachmentInfo {
    pub name: String,
    pub size_bytes: usize,
    pub mime_hint: Option<String>,
}

/// Combined summary for quick UI inspection.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DocumentSummary {
    pub metadata: PdfMetadata,
    pub pages: Vec<PageInfo>,
    pub outline: Vec<OutlineItem>,
}
