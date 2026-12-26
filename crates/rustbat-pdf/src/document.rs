//! Core PDF document handle wrapping `lopdf` and raw immutable bytes.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

use crate::error::{PdfError, Result};
use crate::model::{DocumentSummary, OutlineItem, PageInfo, PdfMetadata};

const MAX_OUTLINE_DEPTH: usize = 32;
const MAX_OUTLINE_ITEMS: usize = 4096;

/// Parsed PDF document retaining its original bytes for zero-copy rendering.
pub struct PdfDocument {
    raw_bytes: Arc<Vec<u8>>,
    doc: Document,
    page_ids: Vec<(u32, ObjectId)>,
}

impl PdfDocument {
    /// Load and parse a PDF from disk.
    pub fn open_file(path: impl AsRef<Path>, password: Option<&str>) -> Result<Self> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|source| PdfError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_bytes(bytes, password)
    }

    /// Parse a PDF from owned bytes.
    pub fn from_bytes(bytes: Vec<u8>, password: Option<&str>) -> Result<Self> {
        let raw_bytes = Arc::new(bytes);
        let doc = if let Some(pw) = password {
            match Document::load_mem_with_options(&raw_bytes, lopdf::LoadOptions::with_password(pw))
            {
                Ok(doc) => doc,
                Err(_) => {
                    // Distinguish wrong password from malformed PDFs.
                    let probe = Document::load_mem(&raw_bytes)
                        .map_err(|e| PdfError::Parse(e.to_string()))?;
                    if probe.is_encrypted() {
                        return Err(PdfError::InvalidPassword);
                    }
                    return Err(PdfError::Parse("failed to load PDF".into()));
                }
            }
        } else {
            let doc = Document::load_mem(&raw_bytes).map_err(|e| PdfError::Parse(e.to_string()))?;
            if doc.is_encrypted() {
                return Err(PdfError::Encrypted);
            }
            doc
        };

        let page_ids: Vec<(u32, ObjectId)> = doc.get_pages().into_iter().collect();
        Ok(Self {
            raw_bytes,
            doc,
            page_ids,
        })
    }

    /// Shared immutable bytes suitable for handing directly to `rustbat-render`.
    #[must_use]
    pub fn raw_bytes(&self) -> Arc<Vec<u8>> {
        Arc::clone(&self.raw_bytes)
    }

    /// Underlying `lopdf::Document` reference.
    #[must_use]
    pub fn lopdf(&self) -> &Document {
        &self.doc
    }

    /// Mutable access to the underlying `lopdf::Document`.
    pub fn lopdf_mut(&mut self) -> &mut Document {
        &mut self.doc
    }

    /// Number of pages in the document.
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.page_ids.len()
    }

    /// Return metadata from the PDF Info dictionary and trailer.
    #[must_use]
    pub fn metadata(&self) -> PdfMetadata {
        let info_dict = self
            .doc
            .trailer
            .get(b"Info")
            .ok()
            .and_then(|obj| self.doc.dereference(obj).ok())
            .and_then(|(_, obj)| obj.as_dict().ok());

        let get_str = |key: &[u8]| -> Option<String> {
            info_dict
                .and_then(|d| d.get(key).ok())
                .and_then(object_to_string)
                .filter(|s| !s.is_empty())
        };

        PdfMetadata {
            title: get_str(b"Title"),
            author: get_str(b"Author"),
            subject: get_str(b"Subject"),
            keywords: get_str(b"Keywords"),
            creator: get_str(b"Creator"),
            producer: get_str(b"Producer"),
            pdf_version: self.doc.version.clone(),
            page_count: self.page_ids.len(),
            encrypted: self.doc.is_encrypted(),
            file_size_bytes: self.raw_bytes.len() as u64,
        }
    }

    /// Geometry and rotation for a 0-based page index.
    pub fn page_info(&self, page_index: usize) -> Result<PageInfo> {
        let &(_num, obj_id) = self
            .page_ids
            .get(page_index)
            .ok_or(PdfError::PageOutOfRange {
                index: page_index,
                count: self.page_ids.len(),
            })?;
        let media_box = self
            .inherited_rect(obj_id, b"MediaBox")
            .unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let crop_box = self.inherited_rect(obj_id, b"CropBox").unwrap_or(media_box);
        let width_pt = (crop_box[2] - crop_box[0]).abs().max(1.0);
        let height_pt = (crop_box[3] - crop_box[1]).abs().max(1.0);
        let rotation_deg = self.inherited_rotation(obj_id);
        Ok(PageInfo {
            index: page_index,
            width_pt,
            height_pt,
            rotation_deg,
        })
    }

    /// Return geometry for all pages.
    pub fn pages(&self) -> Result<Vec<PageInfo>> {
        (0..self.page_ids.len())
            .map(|i| self.page_info(i))
            .collect()
    }

    /// Return document outline (bookmarks) defensively with recursion limits.
    #[must_use]
    pub fn outline(&self) -> Vec<OutlineItem> {
        let Ok(catalog) = self.doc.catalog() else {
            return Vec::new();
        };
        let Ok(outlines_ref) = catalog.get(b"Outlines") else {
            return Vec::new();
        };
        let Ok((_, outlines_obj)) = self.doc.dereference(outlines_ref) else {
            return Vec::new();
        };
        let Ok(outlines_dict) = outlines_obj.as_dict() else {
            return Vec::new();
        };
        let Ok(first_ref) = outlines_dict.get(b"First") else {
            return Vec::new();
        };
        let Ok(first_id) = first_ref.as_reference() else {
            return Vec::new();
        };

        let page_lookup: BTreeMap<ObjectId, usize> = self
            .page_ids
            .iter()
            .enumerate()
            .map(|(idx, &(_, id))| (id, idx))
            .collect();
        let mut budget = MAX_OUTLINE_ITEMS;
        self.read_outline_siblings(first_id, &page_lookup, 0, &mut budget)
    }

    /// Extract plain text from a single 0-based page.
    pub fn extract_page_text(&self, page_index: usize) -> Result<String> {
        let &(page_num, _id) = self
            .page_ids
            .get(page_index)
            .ok_or(PdfError::PageOutOfRange {
                index: page_index,
                count: self.page_ids.len(),
            })?;
        Ok(self.doc.extract_text(&[page_num]).unwrap_or_default())
    }

    /// Extract plain text for every page in document order.
    pub fn extract_all_text(&self) -> Result<Vec<String>> {
        (0..self.page_ids.len())
            .map(|i| self.extract_page_text(i))
            .collect()
    }

    /// Combined summary containing metadata, pages, and outline.
    pub fn summary(&self) -> Result<DocumentSummary> {
        Ok(DocumentSummary {
            metadata: self.metadata(),
            pages: self.pages()?,
            outline: self.outline(),
        })
    }

    /// Save the document to `path` using a sibling temp file and atomic replacement.
    pub fn save_atomic(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let mut buf = Vec::new();
        self.doc
            .save_to(&mut buf)
            .map_err(|e| PdfError::Write(e.to_string()))?;
        let tmp_path = path.with_extension("pdf.tmp");
        std::fs::write(&tmp_path, &buf).map_err(|source| PdfError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        if path.exists() {
            let bak = path.with_extension("pdf.bak");
            let _ = std::fs::remove_file(&bak);
            let _ = std::fs::rename(path, &bak);
        }
        std::fs::rename(&tmp_path, path).map_err(|source| {
            let _ = std::fs::remove_file(&tmp_path);
            PdfError::Io {
                path: path.to_path_buf(),
                source,
            }
        })?;
        self.raw_bytes = Arc::new(buf);
        Ok(())
    }

    fn inherited_rect(&self, mut obj_id: ObjectId, key: &[u8]) -> Option<[f32; 4]> {
        for _ in 0..16 {
            let dict = self.doc.get_object(obj_id).ok()?.as_dict().ok()?;
            if let Ok(val) = dict.get(key) {
                let (_, resolved) = self.doc.dereference(val).ok()?;
                if let Ok(arr) = resolved.as_array()
                    && arr.len() == 4
                {
                    let mut out = [0.0f32; 4];
                    for (i, item) in arr.iter().enumerate() {
                        out[i] = item
                            .as_float()
                            .or_else(|_| item.as_i64().map(|n| n as f32))
                            .ok()?;
                    }
                    return Some(out);
                }
            }
            obj_id = dict.get(b"Parent").ok()?.as_reference().ok()?;
        }
        None
    }

    fn inherited_rotation(&self, mut obj_id: ObjectId) -> u16 {
        for _ in 0..16 {
            let Ok(obj) = self.doc.get_object(obj_id) else {
                break;
            };
            let Ok(dict) = obj.as_dict() else {
                break;
            };
            if let Ok(rot) = dict.get(b"Rotate")
                && let Ok(deg) = rot.as_i64()
            {
                return deg.rem_euclid(360) as u16;
            }
            let Ok(parent) = dict.get(b"Parent").and_then(Object::as_reference) else {
                break;
            };
            obj_id = parent;
        }
        0
    }

    fn read_outline_siblings(
        &self,
        start_id: ObjectId,
        page_lookup: &BTreeMap<ObjectId, usize>,
        depth: usize,
        budget: &mut usize,
    ) -> Vec<OutlineItem> {
        if depth >= MAX_OUTLINE_DEPTH {
            return Vec::new();
        }
        let mut items = Vec::new();
        let mut next = Some(start_id);
        while let Some(curr_id) = next {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            let Ok(dict) = self.doc.get_object(curr_id).and_then(Object::as_dict) else {
                break;
            };
            let title = dict
                .get(b"Title")
                .ok()
                .and_then(object_to_string)
                .unwrap_or_default();
            let page_index = self.resolve_outline_page(dict, page_lookup);
            let children = dict
                .get(b"First")
                .ok()
                .and_then(|o| o.as_reference().ok())
                .map(|first| self.read_outline_siblings(first, page_lookup, depth + 1, budget))
                .unwrap_or_default();
            items.push(OutlineItem {
                title,
                page_index,
                children,
            });
            next = dict.get(b"Next").ok().and_then(|o| o.as_reference().ok());
        }
        items
    }

    fn resolve_outline_page(
        &self,
        dict: &Dictionary,
        page_lookup: &BTreeMap<ObjectId, usize>,
    ) -> Option<usize> {
        let dest = dict.get(b"Dest").ok().or_else(|| {
            dict.get(b"A")
                .ok()
                .and_then(|a| self.doc.dereference(a).ok())
                .and_then(|(_, o)| o.as_dict().ok())
                .and_then(|d| d.get(b"D").ok())
        })?;
        let (_, resolved) = self.doc.dereference(dest).ok()?;
        let arr = resolved.as_array().ok()?;
        let page_ref = arr.first()?.as_reference().ok()?;
        page_lookup.get(&page_ref).copied()
    }
}

fn object_to_string(obj: &Object) -> Option<String> {
    match obj {
        Object::String(bytes, _) => Some(String::from_utf8_lossy(bytes).into_owned()),
        Object::Name(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

/// Generate a deterministic multi-page PDF in memory for tests and fixtures.
pub fn create_test_pdf(title: &str, pages: &[(&str, &str)]) -> Result<Vec<u8>> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! {
            "F1" => font_id,
        },
    });

    let mut page_refs = Vec::with_capacity(pages.len());
    for (heading, body) in pages {
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 24.into()]),
                Operation::new("Td", vec![72.into(), 720.into()]),
                Operation::new("Tj", vec![Object::string_literal(*heading)]),
                Operation::new("Tf", vec!["F1".into(), 12.into()]),
                Operation::new("Td", vec![0.into(), (-36).into()]),
                Operation::new("Tj", vec![Object::string_literal(*body)]),
                Operation::new("ET", vec![]),
            ],
        };
        let encoded = content
            .encode()
            .map_err(|e| PdfError::Write(e.to_string()))?;
        let content_id = doc.add_object(Stream::new(dictionary! {}, encoded));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => resources_id,
            "Contents" => content_id,
        });
        page_refs.push(page_id);
    }

    let kids: Vec<Object> = page_refs.iter().map(|&id| id.into()).collect();
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => page_refs.len() as i64,
        }),
    );

    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    let info_id = doc.add_object(dictionary! {
        "Title" => Object::string_literal(title),
        "Producer" => Object::string_literal("RustBat"),
    });
    doc.trailer.set("Root", catalog_id);
    doc.trailer.set("Info", info_id);

    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| PdfError::Write(e.to_string()))?;
    Ok(out)
}
