//! End-to-end QA workflows over disposable, generated PDF fixtures.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use lopdf::Object;
use rustbat_annotations::{Annotation, AnnotationKind, AnnotationStore, read_annotations_from_pdf};
use rustbat_convert::{compare_documents, compress_pdf, merge_pdfs, split_pdf_range};
use rustbat_editor::{EditorHistory, insert_text_box};
use rustbat_forms::{
    FormFieldKind, add_form_field, flatten_form_fields, list_fields, reset_form_fields,
    set_form_field_value, validate_required_fields,
};
use rustbat_pdf::{PdfDocument, create_test_pdf};
use rustbat_search::{DocumentSearchIndex, SearchOptions};
use rustbat_security::{PdfPermissions, decrypt_pdf_with_password, encrypt_pdf_with_password};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rustbat-qa-{label}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).expect("create disposable directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(pages: &[(&str, &str)]) -> Vec<u8> {
    create_test_pdf("RustBat QA fixture", pages).expect("generate fixture PDF")
}

fn save(doc: &mut lopdf::Document) -> Vec<u8> {
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).expect("serialize fixture PDF");
    bytes
}

#[test]
fn open_search_annotate_save_and_reopen() {
    let temp = TempDir::new("open-search-annotate");
    let path = temp.path().join("workflow.pdf");
    std::fs::write(
        &path,
        fixture(&[
            ("First", "Findable RustBat marker."),
            ("Second", "Other text."),
        ]),
    )
    .expect("write fixture");

    let opened = PdfDocument::open_file(&path, None).expect("open fixture");
    let index = DocumentSearchIndex::from_pages(opened.extract_all_text().unwrap());
    let cancel = AtomicBool::new(false);
    let hits = index
        .search("Findable", &SearchOptions::default(), &cancel)
        .expect("search opened PDF");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].page_index, 0);

    let mut doc = lopdf::Document::load_mem(&opened.raw_bytes()).expect("load editable PDF");
    let mut annotations = AnnotationStore::new();
    annotations.add(Annotation {
        id: "qa-note".into(),
        page_index: 0,
        kind: AnnotationKind::Note,
        rect: [72.0, 700.0, 180.0, 720.0],
        color_rgb: [0.2, 0.4, 0.8],
        author: "QA".into(),
        contents: "Reviewed searchable marker".into(),
        opacity: 1.0,
        stroke_width: 1.0,
        resolved: false,
        replies: Vec::new(),
    });
    annotations
        .write_to_pdf(&mut doc)
        .expect("write annotation");
    std::fs::write(&path, save(&mut doc)).expect("save annotated PDF");
    let reopened = PdfDocument::open_file(&path, None).expect("reopen saved PDF");
    let parsed = lopdf::Document::load_mem(&reopened.raw_bytes()).unwrap();
    let saved_annotations = read_annotations_from_pdf(&parsed, 0).unwrap();
    assert_eq!(saved_annotations.len(), 1);
    assert_eq!(saved_annotations[0].contents, "Reviewed searchable marker");
}

#[test]
fn edit_undo_redo_save_as_and_reopen() {
    let temp = TempDir::new("edit-undo-redo");
    let output = temp.path().join("edited-copy.pdf");
    let original = fixture(&[("Page", "Original body.")]);
    let mut history = EditorHistory::new(8);
    history.push_bytes(original.clone());

    let mut edited = lopdf::Document::load_mem(&original).unwrap();
    insert_text_box(&mut edited, 0, 72.0, 650.0, "Added by QA", 12.0, [0, 0, 0])
        .expect("edit page");
    let edited_bytes = save(&mut edited);
    history.push_bytes(edited_bytes.clone());
    assert!(history.can_undo());
    assert_eq!(history.undo(), Some(original.as_slice()));
    assert!(history.can_redo());
    let redone = history.redo().expect("redo edit");
    assert_eq!(redone, edited_bytes.as_slice());
    std::fs::write(&output, redone).expect("save as");
    let reopened = PdfDocument::open_file(&output, None).expect("reopen Save As output");
    assert!(
        reopened
            .extract_page_text(0)
            .unwrap()
            .contains("Added by QA")
    );
}

#[test]
fn form_fill_validate_reset_refill_flatten_and_reopen() {
    let mut doc =
        lopdf::Document::load_mem(&fixture(&[("Form", "Disposable form fixture.")])).unwrap();
    add_form_field(
        &mut doc,
        0,
        "required_name",
        FormFieldKind::Text,
        [72.0, 700.0, 220.0, 725.0],
        "",
    )
    .expect("add required field");
    let field_id = doc
        .objects
        .iter()
        .find_map(|(id, object)| {
            let dict = object.as_dict().ok()?;
            (dict.get(b"T").ok()?.as_str().ok()? == b"required_name").then_some(*id)
        })
        .expect("find required field object");
    doc.get_object_mut(field_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Ff", Object::Integer(1 << 1));

    assert_eq!(validate_required_fields(&doc), vec!["required_name"]);
    set_form_field_value(&mut doc, "required_name", "A. Reader").expect("fill required field");
    assert!(validate_required_fields(&doc).is_empty());
    reset_form_fields(&mut doc).expect("reset form");
    assert_eq!(validate_required_fields(&doc), vec!["required_name"]);
    set_form_field_value(&mut doc, "required_name", "B. Reader").expect("refill required field");
    flatten_form_fields(&mut doc).expect("flatten form");
    let bytes = save(&mut doc);
    let reopened = lopdf::Document::load_mem(&bytes).expect("reopen flattened form");
    assert!(list_fields(&reopened).is_empty());
    assert!(
        reopened
            .extract_text(&[1])
            .unwrap_or_default()
            .contains("B. Reader")
    );
}

#[test]
fn merge_split_compress_and_compare_documents() {
    let first = fixture(&[("One", "Alpha page."), ("Two", "Beta page.")]);
    let second = fixture(&[("Three", "Gamma page.")]);
    let merged = merge_pdfs(&[first.clone(), second]).expect("merge fixtures");
    let merged_doc = PdfDocument::from_bytes(merged.clone(), None).expect("open merged PDF");
    assert_eq!(merged_doc.page_count(), 3);

    let split = split_pdf_range(&merged, 1, 2).expect("split merged PDF");
    let split_doc = PdfDocument::from_bytes(split, None).expect("open split PDF");
    assert_eq!(split_doc.page_count(), 2);
    let compressed = compress_pdf(&merged).expect("compress merged PDF");
    let compressed_doc = PdfDocument::from_bytes(compressed, None).expect("open compressed PDF");
    assert_eq!(compressed_doc.page_count(), 3);
    let original_doc = PdfDocument::from_bytes(first, None).unwrap();
    let diff = compare_documents(&original_doc, &compressed_doc).expect("compare documents");
    assert_eq!(diff.left_pages, 2);
    assert_eq!(diff.right_pages, 3);
    assert_eq!(diff.changed_pages, vec![2]);
}

#[test]
fn protect_reject_wrong_password_authorized_open_and_decrypt() {
    let original = fixture(&[("Protected", "Authorized access marker.")]);
    let protected = encrypt_pdf_with_password(
        &original,
        "reader-password",
        "owner-password",
        PdfPermissions::default(),
    )
    .expect("protect fixture");
    let temp = TempDir::new("password");
    let path = temp.path().join("protected.pdf");
    std::fs::write(&path, &protected).expect("write protected fixture");
    assert!(PdfDocument::open_file(&path, Some("wrong-password")).is_err());
    let authorized =
        PdfDocument::open_file(&path, Some("reader-password")).expect("authorized open");
    assert!(
        authorized
            .extract_page_text(0)
            .unwrap()
            .contains("Authorized access marker")
    );
    let decrypted = decrypt_pdf_with_password(&protected, "reader-password").expect("decrypt");
    let reopened = PdfDocument::from_bytes(decrypted, None).expect("open decrypted output");
    assert!(!reopened.metadata().encrypted);
    assert!(
        reopened
            .extract_page_text(0)
            .unwrap()
            .contains("Authorized access marker")
    );
}

#[test]
fn unicode_long_paths_and_invalid_files_fail_gracefully() {
    let temp = TempDir::new("paths-errors");
    let unicode_path = temp.path().join("Résumé-日本語.pdf");
    std::fs::write(&unicode_path, fixture(&[("Unicode", "Path fixture.")])).unwrap();
    assert_eq!(
        PdfDocument::open_file(&unicode_path, None)
            .unwrap()
            .page_count(),
        1
    );

    let mut long_path = temp.path().to_path_buf();
    for index in 0..12 {
        long_path.push(format!("nested-segment-{index:02}-{}", "x".repeat(24)));
    }
    std::fs::create_dir_all(&long_path).unwrap();
    let long_file = long_path.join("long-path.pdf");
    std::fs::write(&long_file, fixture(&[("Long", "Path fixture.")])).unwrap();
    assert_eq!(
        PdfDocument::open_file(&long_file, None)
            .unwrap()
            .page_count(),
        1
    );

    let malformed = temp.path().join("malformed.pdf");
    std::fs::write(&malformed, b"%PDF-1.7\nnot a valid object table").unwrap();
    let malformed_result = std::panic::catch_unwind(|| PdfDocument::open_file(&malformed, None));
    assert!(malformed_result.is_ok());
    assert!(malformed_result.unwrap().is_err());
    let missing = temp.path().join("missing.pdf");
    let missing_result = std::panic::catch_unwind(|| PdfDocument::open_file(&missing, None));
    assert!(missing_result.is_ok());
    assert!(missing_result.unwrap().is_err());
}
