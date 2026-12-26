//! Interoperable PDF annotations (`/Annots`), threaded comments, and undo/redo history.

use lopdf::{Document, Object, ObjectId, StringFormat, dictionary};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum AnnotationError {
    #[error("Page index {0} out of range")]
    PageOutOfRange(usize),
    #[error("Annotation error: {0}")]
    Invalid(String),
    #[error("Page rotation must be a multiple of 90 degrees")]
    InvalidRotation,
}

pub type Result<T> = std::result::Result<T, AnnotationError>;

/// Convert a PDF user-space rectangle into a top-left-origin viewport rectangle.
/// `crop_box` is `[left, bottom, right, top]`; viewport dimensions are swapped at 90/270°.
pub fn pdf_rect_to_view(rect: [f32; 4], crop_box: [f32; 4], rotation: u16) -> Result<[f32; 4]> {
    transform_rect(rect, crop_box, rotation, false)
}

/// Convert a top-left-origin viewport rectangle back to PDF user-space coordinates.
pub fn view_rect_to_pdf(rect: [f32; 4], crop_box: [f32; 4], rotation: u16) -> Result<[f32; 4]> {
    transform_rect(rect, crop_box, rotation, true)
}

fn transform_rect(
    rect: [f32; 4],
    crop: [f32; 4],
    rotation: u16,
    inverse: bool,
) -> Result<[f32; 4]> {
    if !matches!(rotation, 0 | 90 | 180 | 270) {
        return Err(AnnotationError::InvalidRotation);
    }
    if rect.iter().chain(crop.iter()).any(|v| !v.is_finite())
        || rect[2] <= rect[0]
        || rect[3] <= rect[1]
        || crop[2] <= crop[0]
        || crop[3] <= crop[1]
    {
        return Err(AnnotationError::Invalid(
            "invalid rectangle or crop box".into(),
        ));
    }
    let map = |x: f32, y: f32| -> [f32; 2] {
        if inverse {
            match rotation {
                0 => [crop[0] + x, crop[3] - y],
                90 => [crop[0] + y, crop[1] + x],
                180 => [crop[2] - x, crop[1] + y],
                270 => [crop[2] - y, crop[3] - x],
                _ => unreachable!(),
            }
        } else {
            let x = x - crop[0];
            let y = y - crop[1];
            match rotation {
                0 => [x, crop[3] - (crop[1] + y)],
                90 => [y, x],
                180 => [crop[2] - crop[0] - x, y],
                270 => [crop[3] - crop[1] - y, crop[2] - crop[0] - x],
                _ => unreachable!(),
            }
        }
    };
    let corners = [
        map(rect[0], rect[1]),
        map(rect[0], rect[3]),
        map(rect[2], rect[1]),
        map(rect[2], rect[3]),
    ];
    let mut out = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for [x, y] in corners {
        out[0] = out[0].min(x);
        out[1] = out[1].min(y);
        out[2] = out[2].max(x);
        out[3] = out[3].max(y);
    }
    Ok(out)
}

/// Supported annotation types. UI-oriented names map to interoperable PDF subtypes.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum AnnotationKind {
    #[default]
    Highlight,
    Underline,
    Strikethrough,
    StrikeOut,
    Squiggly,
    Text,
    Note,
    Rectangle,
    Square,
    Circle,
    Arrow,
    Line,
    FreehandInk,
    Ink,
    Stamp,
}

impl AnnotationKind {
    #[must_use]
    pub const fn pdf_subtype(self) -> &'static str {
        match self {
            Self::Highlight => "Highlight",
            Self::Underline => "Underline",
            Self::Strikethrough | Self::StrikeOut => "StrikeOut",
            Self::Squiggly => "Squiggly",
            Self::Text | Self::Note => "Text",
            Self::Rectangle | Self::Square => "Square",
            Self::Circle => "Circle",
            Self::Arrow | Self::Line => "Line",
            Self::FreehandInk | Self::Ink => "Ink",
            Self::Stamp => "Stamp",
        }
    }
}

/// A reply in an annotation's threaded discussion.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommentReply {
    pub author: String,
    pub text: String,
    pub timestamp: String,
}

/// An annotation attached to a PDF page in PDF user-space coordinates.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Annotation {
    pub id: String,
    pub page_index: usize,
    pub kind: AnnotationKind,
    pub rect: [f32; 4],
    pub color_rgb: [f32; 3],
    pub author: String,
    pub contents: String,
    pub opacity: f32,
    pub stroke_width: f32,
    pub resolved: bool,
    pub replies: Vec<CommentReply>,
}

impl Annotation {
    pub fn resolve(&mut self) {
        self.resolved = true;
    }

    pub fn reopen(&mut self) {
        self.resolved = false;
    }

    pub fn add_reply(&mut self, reply: CommentReply) {
        self.replies.push(reply);
    }
}

/// Undo/redo command stack for annotation state.
#[derive(Clone, Debug, Default)]
pub struct AnnotationStore {
    items: Vec<Annotation>,
    undo_stack: Vec<Vec<Annotation>>,
    redo_stack: Vec<Vec<Annotation>>,
}

impl AnnotationStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, ann: Annotation) {
        self.checkpoint();
        self.items.push(ann);
    }

    pub fn remove(&mut self, id: &str) -> bool {
        if let Some(pos) = self.items.iter().position(|a| a.id == id) {
            self.checkpoint();
            self.items.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn toggle_resolved(&mut self, id: &str) -> bool {
        if let Some(pos) = self.items.iter().position(|a| a.id == id) {
            self.checkpoint();
            self.items[pos].resolved = !self.items[pos].resolved;
            true
        } else {
            false
        }
    }

    pub fn reply(&mut self, id: &str, reply: CommentReply) -> bool {
        if let Some(pos) = self.items.iter().position(|a| a.id == id) {
            self.checkpoint();
            self.items[pos].add_reply(reply);
            true
        } else {
            false
        }
    }

    /// Move an annotation rectangle by a PDF user-space offset.
    pub fn move_annotation(&mut self, id: &str, dx: f32, dy: f32) -> bool {
        let Some(pos) = self.items.iter().position(|a| a.id == id) else {
            return false;
        };
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        self.checkpoint();
        self.items[pos].rect[0] += dx;
        self.items[pos].rect[2] += dx;
        self.items[pos].rect[1] += dy;
        self.items[pos].rect[3] += dy;
        true
    }

    /// Replace an annotation rectangle in PDF user-space coordinates.
    pub fn resize_annotation(&mut self, id: &str, new_rect: [f32; 4]) -> bool {
        let Some(pos) = self.items.iter().position(|a| a.id == id) else {
            return false;
        };
        if new_rect.iter().any(|v| !v.is_finite())
            || new_rect[2] <= new_rect[0]
            || new_rect[3] <= new_rect[1]
        {
            return false;
        }
        self.checkpoint();
        self.items[pos].rect = new_rect;
        true
    }

    /// Set an annotation's normalized RGB color.
    pub fn recolor_annotation(&mut self, id: &str, rgb: [f32; 3]) -> bool {
        let Some(pos) = self.items.iter().position(|a| a.id == id) else {
            return false;
        };
        if rgb.iter().any(|v| !v.is_finite()) {
            return false;
        }
        self.checkpoint();
        self.items[pos].color_rgb = rgb.map(|v| v.clamp(0.0, 1.0));
        true
    }

    /// Create a copy with an offset rectangle and a unique identifier.
    pub fn duplicate_annotation(&mut self, id: &str, offset: [f32; 2]) -> bool {
        let Some(source) = self.items.iter().find(|a| a.id == id).cloned() else {
            return false;
        };
        if offset.iter().any(|v| !v.is_finite()) {
            return false;
        }
        self.checkpoint();
        let mut copy = source;
        copy.rect[0] += offset[0];
        copy.rect[2] += offset[0];
        copy.rect[1] += offset[1];
        copy.rect[3] += offset[1];
        let base = format!("{}-copy", copy.id);
        let mut candidate = base.clone();
        let mut suffix = 2;
        while self.items.iter().any(|a| a.id == candidate) {
            candidate = format!("{base}-{suffix}");
            suffix += 1;
        }
        copy.id = candidate;
        self.items.push(copy);
        true
    }

    /// Update annotation contents.
    pub fn update_contents(&mut self, id: &str, text: impl Into<String>) -> bool {
        let Some(pos) = self.items.iter().position(|a| a.id == id) else {
            return false;
        };
        self.checkpoint();
        self.items[pos].contents = text.into();
        true
    }

    #[must_use]
    pub fn list(&self) -> &[Annotation] {
        &self.items
    }

    #[must_use]
    pub fn for_page(&self, page_index: usize) -> Vec<&Annotation> {
        self.items
            .iter()
            .filter(|a| a.page_index == page_index)
            .collect()
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.items.clone());
            self.items = prev;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.items.clone());
            self.items = next;
            true
        } else {
            false
        }
    }

    /// Append supported annotations to existing page `/Annots` arrays.
    pub fn write_to_pdf(&self, doc: &mut Document) -> Result<()> {
        let pages: Vec<(u32, ObjectId)> = doc.get_pages().into_iter().collect();
        for ann in &self.items {
            let &(_num, page_id) = pages
                .get(ann.page_index)
                .ok_or(AnnotationError::PageOutOfRange(ann.page_index))?;
            let mut annot = dictionary! {
                "Type" => "Annot", "Subtype" => ann.kind.pdf_subtype(),
                "Rect" => reals(&ann.rect), "C" => reals(&ann.color_rgb),
                "T" => Object::string_literal(ann.author.as_str()),
                "Contents" => Object::string_literal(ann.contents.as_str()),
                "CA" => Object::Real(f64::from(ann.opacity.clamp(0.0, 1.0))),
                "BS" => dictionary! { "W" => Object::Real(f64::from(ann.stroke_width.max(0.0))) },
                "RustBatId" => Object::string_literal(ann.id.as_str()),
                "RustBatResolved" => Object::Integer(i64::from(ann.resolved)),
                "RustBatReplies" => replies_to_object(&ann.replies),
            };
            if ann.kind == AnnotationKind::Arrow {
                annot.set(
                    "LE",
                    vec![
                        Object::Name(b"None".to_vec()),
                        Object::Name(b"OpenArrow".to_vec()),
                    ],
                );
            }
            if matches!(ann.kind, AnnotationKind::FreehandInk | AnnotationKind::Ink) {
                annot.set(
                    "InkList",
                    Object::Array(vec![Object::Array(vec![
                        Object::Real(f64::from(ann.rect[0])),
                        Object::Real(f64::from(ann.rect[1])),
                        Object::Real(f64::from(ann.rect[2])),
                        Object::Real(f64::from(ann.rect[3])),
                    ])]),
                );
            }
            let ann_id = doc.add_object(Object::Dictionary(annot));
            let page_dict = doc
                .get_object_mut(page_id)
                .and_then(Object::as_dict_mut)
                .map_err(|e| AnnotationError::Invalid(e.to_string()))?;
            match page_dict.get_mut(b"Annots") {
                Ok(Object::Array(arr)) => arr.push(ann_id.into()),
                Ok(Object::Reference(existing)) => {
                    let existing = *existing;
                    page_dict.set(
                        "Annots",
                        Object::Array(vec![Object::Reference(existing), ann_id.into()]),
                    );
                }
                _ => page_dict.set("Annots", Object::Array(vec![ann_id.into()])),
            }
        }
        Ok(())
    }

    fn checkpoint(&mut self) {
        self.undo_stack.push(self.items.clone());
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }
}

/// Read annotations from a zero-based page index in a PDF document.
pub fn read_annotations_from_pdf(doc: &Document, page_index: usize) -> Result<Vec<Annotation>> {
    let pages: Vec<(u32, ObjectId)> = doc.get_pages().into_iter().collect();
    let &(_num, page_id) = pages
        .get(page_index)
        .ok_or(AnnotationError::PageOutOfRange(page_index))?;
    let page = doc
        .get_object(page_id)
        .and_then(Object::as_dict)
        .map_err(|e| AnnotationError::Invalid(e.to_string()))?;
    let Some(annots_obj) = page.get(b"Annots").ok() else {
        return Ok(Vec::new());
    };
    let annots = resolve(doc, annots_obj)
        .and_then(Object::as_array)
        .map_err(|e| AnnotationError::Invalid(e.to_string()))?;
    let result = annots
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let obj = resolve(doc, item).ok()?;
            let dict = obj.as_dict().ok()?;
            let subtype = dict
                .get(b"Subtype")
                .ok()
                .and_then(|o| resolve(doc, o).ok())?
                .as_name()
                .ok()?;
            let kind = kind_from_subtype(subtype)?;
            let id = dict
                .get(b"RustBatId")
                .ok()
                .and_then(|o| read_text(doc, o))
                .unwrap_or_else(|| format!("pdf-{page_index}-{i}"));
            let rect = dict
                .get(b"Rect")
                .ok()
                .and_then(|o| read_nums(doc, o))
                .unwrap_or([0.0; 4]);
            let color_rgb = dict
                .get(b"C")
                .ok()
                .and_then(|o| read_nums(doc, o))
                .unwrap_or([0.0; 3]);
            let author = dict
                .get(b"T")
                .ok()
                .and_then(|o| read_text(doc, o))
                .unwrap_or_default();
            let contents = dict
                .get(b"Contents")
                .ok()
                .and_then(|o| read_text(doc, o))
                .unwrap_or_default();
            let opacity = dict
                .get(b"CA")
                .ok()
                .and_then(|o| read_number(doc, o))
                .unwrap_or(1.0);
            let stroke_width = dict
                .get(b"BS")
                .ok()
                .and_then(|o| resolve(doc, o).ok())
                .and_then(|o| o.as_dict().ok())
                .and_then(|d| d.get(b"W").ok())
                .and_then(|o| read_number(doc, o))
                .unwrap_or(1.0);
            let resolved = dict
                .get(b"RustBatResolved")
                .ok()
                .and_then(|o| read_number(doc, o))
                .is_some_and(|v| v != 0.0);
            let replies = dict
                .get(b"RustBatReplies")
                .ok()
                .and_then(|o| resolve(doc, o).ok())
                .and_then(|o| o.as_array().ok())
                .map(|a| a.iter().filter_map(|r| reply_from_object(doc, r)).collect())
                .unwrap_or_default();
            Some(Annotation {
                id,
                page_index,
                kind,
                rect,
                color_rgb,
                author,
                contents,
                opacity,
                stroke_width,
                resolved,
                replies,
            })
        })
        .collect::<Vec<_>>();
    Ok(result)
}

fn reals<const N: usize>(values: &[f32; N]) -> Object {
    Object::Array(values.iter().map(|v| Object::Real(f64::from(*v))).collect())
}
fn resolve<'a>(doc: &'a Document, obj: &'a Object) -> lopdf::Result<&'a Object> {
    if let Object::Reference(id) = obj {
        doc.get_object(*id)
    } else {
        Ok(obj)
    }
}
fn read_number(doc: &Document, obj: &Object) -> Option<f32> {
    match resolve(doc, obj).ok()? {
        Object::Real(v) => Some(*v as f32),
        Object::Integer(v) => Some(*v as f32),
        _ => None,
    }
}
fn read_nums<const N: usize>(doc: &Document, obj: &Object) -> Option<[f32; N]> {
    let arr = resolve(doc, obj).ok()?.as_array().ok()?;
    if arr.len() < N {
        return None;
    }
    let mut out = [0.0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = read_number(doc, &arr[i])?;
    }
    Some(out)
}
fn read_text(doc: &Document, obj: &Object) -> Option<String> {
    match resolve(doc, obj).ok()? {
        Object::String(bytes, StringFormat::Literal | StringFormat::Hexadecimal) => {
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
        Object::Name(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}
fn kind_from_subtype(subtype: &[u8]) -> Option<AnnotationKind> {
    match subtype {
        b"Highlight" => Some(AnnotationKind::Highlight),
        b"Underline" => Some(AnnotationKind::Underline),
        b"StrikeOut" => Some(AnnotationKind::StrikeOut),
        b"Squiggly" => Some(AnnotationKind::Squiggly),
        b"Text" => Some(AnnotationKind::Text),
        b"Square" => Some(AnnotationKind::Square),
        b"Circle" => Some(AnnotationKind::Circle),
        b"Line" => Some(AnnotationKind::Line),
        b"Ink" => Some(AnnotationKind::Ink),
        b"Stamp" => Some(AnnotationKind::Stamp),
        _ => None,
    }
}
fn replies_to_object(replies: &[CommentReply]) -> Object {
    Object::Array(replies.iter().map(|r| Object::Dictionary(dictionary! {
        "Author" => Object::string_literal(r.author.as_str()), "Text" => Object::string_literal(r.text.as_str()),
        "Timestamp" => Object::string_literal(r.timestamp.as_str()),
    })).collect())
}
fn reply_from_object(doc: &Document, obj: &Object) -> Option<CommentReply> {
    let dict = resolve(doc, obj).ok()?.as_dict().ok()?;
    Some(CommentReply {
        author: dict
            .get(b"Author")
            .ok()
            .and_then(|o| read_text(doc, o))
            .unwrap_or_default(),
        text: dict
            .get(b"Text")
            .ok()
            .and_then(|o| read_text(doc, o))
            .unwrap_or_default(),
        timestamp: dict
            .get(b"Timestamp")
            .ok()
            .and_then(|o| read_text(doc, o))
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_page() -> (Document, ObjectId) {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let existing = doc.add_object(
            dictionary! { "Type" => "Annot", "Subtype" => "Text", "Contents" => "keep me" },
        );
        let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()], "Annots" => vec![existing.into()] });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(
                dictionary! { "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1 },
            ),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        (doc, page_id)
    }

    fn annotation(kind: AnnotationKind) -> Annotation {
        Annotation {
            id: format!("ann-{}", kind.pdf_subtype()),
            page_index: 0,
            kind,
            rect: [10.0, 20.0, 120.0, 36.0],
            color_rgb: [0.2, 0.4, 0.8],
            author: "Reviewer".into(),
            contents: "Check this".into(),
            opacity: 0.75,
            stroke_width: 2.5,
            resolved: true,
            replies: vec![CommentReply {
                author: "A".into(),
                text: "Reply".into(),
                timestamp: "now".into(),
            }],
        }
    }

    #[test]
    fn writes_and_reads_all_requested_pdf_subtypes_and_metadata() {
        let kinds = [
            AnnotationKind::Highlight,
            AnnotationKind::Underline,
            AnnotationKind::StrikeOut,
            AnnotationKind::Text,
            AnnotationKind::Square,
            AnnotationKind::Circle,
            AnnotationKind::Line,
            AnnotationKind::Ink,
            AnnotationKind::Stamp,
        ];
        let mut store = AnnotationStore::new();
        for kind in kinds {
            store.add(annotation(kind));
        }
        let (mut doc, page_id) = one_page();
        store.write_to_pdf(&mut doc).unwrap();
        assert_eq!(
            doc.get_object(page_id)
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"Annots")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            10
        );
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let loaded = Document::load_mem(&bytes).unwrap();
        let read = read_annotations_from_pdf(&loaded, 0).unwrap();
        assert_eq!(read.len(), 10);
        assert_eq!(read[0].contents, "keep me");
        for (got, kind) in read[1..].iter().zip(kinds) {
            assert_eq!(got.kind.pdf_subtype(), kind.pdf_subtype());
            assert_eq!(got.contents, "Check this");
            assert_eq!(got.color_rgb, [0.2, 0.4, 0.8]);
            assert_eq!(got.replies.len(), 1);
            assert_eq!(got.replies[0].text, "Reply");
            assert!(got.resolved);
        }
        assert_eq!(read[1].opacity, 0.75);
        assert_eq!(read[1].stroke_width, 2.5);
    }

    #[test]
    fn rotated_page_annotation_geometry_survives_save_reload() {
        let (mut doc, page_id) = one_page();
        doc.get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Rotate", 90);
        let mut store = AnnotationStore::new();
        let expected = annotation(AnnotationKind::Square);
        store.add(expected.clone());
        store.write_to_pdf(&mut doc).unwrap();

        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let loaded = Document::load_mem(&bytes).unwrap();
        let loaded_page = *loaded.get_pages().values().next().unwrap();
        assert_eq!(
            loaded
                .get_dictionary(loaded_page)
                .unwrap()
                .get(b"Rotate")
                .unwrap()
                .as_i64()
                .unwrap(),
            90
        );
        let restored = read_annotations_from_pdf(&loaded, 0).unwrap();
        let restored = restored.iter().find(|item| item.id == expected.id).unwrap();
        assert_eq!(restored.rect, expected.rect);
        assert_eq!(restored.kind, expected.kind);
        assert_eq!(restored.contents, expected.contents);
    }

    #[test]
    fn store_undo_redo_includes_replies_and_resolution() {
        let mut store = AnnotationStore::new();
        store.add(annotation(AnnotationKind::Highlight));
        assert!(store.reply(
            "ann-Highlight",
            CommentReply {
                author: "B".into(),
                text: "Second".into(),
                timestamp: "later".into()
            }
        ));
        assert_eq!(store.list()[0].replies.len(), 2);
        assert!(store.undo());
        assert_eq!(store.list()[0].replies.len(), 1);
        assert!(store.redo());
        assert_eq!(store.list()[0].replies.len(), 2);
    }

    #[test]
    fn manipulation_methods_checkpoint_and_restore_all_fields() {
        let mut store = AnnotationStore::new();
        store.add(annotation(AnnotationKind::Highlight));
        let original = store.list()[0].clone();
        assert!(store.move_annotation(&original.id, 5.0, -3.0));
        assert_eq!(store.list()[0].rect, [15.0, 17.0, 125.0, 33.0]);
        assert!(store.undo());
        assert_eq!(store.list()[0].rect, original.rect);
        assert!(store.redo());
        assert_eq!(store.list()[0].rect, [15.0, 17.0, 125.0, 33.0]);

        assert!(store.resize_annotation(&original.id, [1.0, 2.0, 30.0, 40.0]));
        assert!(store.undo());
        assert_eq!(store.list()[0].rect, [15.0, 17.0, 125.0, 33.0]);
        assert!(store.recolor_annotation(&original.id, [0.1, 0.5, 2.0]));
        assert_eq!(store.list()[0].color_rgb, [0.1, 0.5, 1.0]);
        assert!(store.undo());
        assert_eq!(store.list()[0].color_rgb, original.color_rgb);
        assert!(store.duplicate_annotation(&original.id, [7.0, 9.0]));
        assert_eq!(store.list().len(), 2);
        assert_eq!(store.list()[1].rect, [22.0, 26.0, 132.0, 42.0]);
        assert!(store.undo());
        assert_eq!(store.list().len(), 1);
        assert!(store.update_contents(&original.id, "Updated"));
        assert_eq!(store.list()[0].contents, "Updated");
        assert!(store.undo());
        assert_eq!(store.list()[0].contents, original.contents);
        assert!(store.redo());
        assert_eq!(store.list()[0].contents, "Updated");
    }

    #[test]
    fn annotation_rect_round_trips_with_crop_box_and_page_rotations() {
        let crop = [37.0, 81.0, 537.0, 781.0];
        let rect = [92.5, 143.25, 284.75, 319.5];
        for rotation in [0, 90, 180, 270] {
            let view = pdf_rect_to_view(rect, crop, rotation).unwrap();
            let round_trip = view_rect_to_pdf(view, crop, rotation).unwrap();
            for (actual, expected) in round_trip.into_iter().zip(rect) {
                assert!((actual - expected).abs() < 0.0001, "rotation {rotation}");
            }
        }
        assert!(matches!(
            pdf_rect_to_view(rect, crop, 45),
            Err(AnnotationError::InvalidRotation)
        ));
    }
}
