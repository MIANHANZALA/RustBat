//! End-to-end round-trip integration tests using generated fixture PDFs only.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rustbat_annotations::{
    Annotation, AnnotationKind, AnnotationStore, CommentReply, read_annotations_from_pdf,
};
use rustbat_convert::{
    CompressionProfile, ExportRange, compress_pdf_with_profile, export_docx, export_docx_range,
    export_html, export_markdown, export_page_png, export_plain_text, export_pptx,
    export_pptx_range, export_svg, export_xlsx, export_xlsx_multisheet, export_xlsx_range,
    import_docx_to_pdf, import_markdown_to_pdf, import_txt_to_pdf, split_pdf_range,
};
use rustbat_core::atomic_file;
use rustbat_editor::{
    EditorHistory, PageContentKind, TextAlign, WatermarkColor, add_page_numbers, add_watermark,
    classify_page, delete_page, duplicate_page, encode_winansi, extract_page_images,
    extract_text_spans, insert_blank_page, insert_multiline_text_box,
    insert_multiline_text_box_styled, insert_rgb_image_xobject, insert_text_box,
    inspect_page_fonts, replace_page_text, reverse_pages, rotate_page, set_page_crop_box,
};
use rustbat_forms::{
    FormFieldKind, add_form_field, export_fields_json, flatten_form_fields, list_fields,
    set_form_field_value,
};
use rustbat_pdf::{PdfDocument, create_test_pdf};
use rustbat_render::{AsyncRenderPool, RenderRequest};
use rustbat_render::{BoundedRenderCache, PdfRenderer, RenderError, RenderKey};
use rustbat_search::{CommandItem, DocumentSearchIndex, SearchOptions, rank_commands};
use rustbat_security::{
    PdfPermissions, decrypt_pdf_with_password, encrypt_pdf_with_password, inspect_redaction_risks,
    inspect_security, redact_terms_in_pdf, redact_text_in_pdf, sanitize_document, scrub_metadata,
    verify_text_removed,
};
use rustbat_signatures::{
    SignatureMetadata, VerificationStatus, classify_pkcs7_report, load_cert_pem_or_der,
    load_pkcs8_key_pem_or_der, sha256_hex, sign_digest_record, verify_digest, verify_digest_record,
    verify_pdf_pkcs7,
};

fn sample_pdf() -> Vec<u8> {
    create_test_pdf(
        "RustBat RoundTrip",
        &[
            ("Chapter One", "Pure Rust PDF rendering and editing."),
            ("Chapter Two", "Searchable Unicode text سلام دنیا 2026."),
            ("Chapter Three", "Final page for split verification."),
        ],
    )
    .expect("generate fixture pdf")
}

#[test]
fn password_encryption_round_trip_opens_for_user_and_owner() {
    let original = create_test_pdf(
        "Password round trip",
        &[("Page", "PASSWORD_ROUNDTRIP_MARKER")],
    )
    .unwrap();
    let encrypted = encrypt_pdf_with_password(
        &original,
        "user-secret",
        "owner-secret",
        PdfPermissions::default(),
    )
    .unwrap();
    assert!(
        lopdf::Document::load_mem(&encrypted)
            .unwrap()
            .is_encrypted()
    );
    assert!(
        lopdf::Document::load_mem_with_options(
            &encrypted,
            lopdf::LoadOptions::with_password("wrong-secret")
        )
        .is_err()
    );
    for password in ["user-secret", "owner-secret"] {
        let opened = lopdf::Document::load_mem_with_options(
            &encrypted,
            lopdf::LoadOptions::with_password(password),
        )
        .unwrap();
        assert!(
            opened
                .extract_text(&[1])
                .unwrap()
                .contains("PASSWORD_ROUNDTRIP_MARKER")
        );
    }
    let decrypted = decrypt_pdf_with_password(&encrypted, "user-secret").unwrap();
    let reopened = lopdf::Document::load_mem(&decrypted).unwrap();
    assert!(!reopened.is_encrypted());
    assert!(
        reopened
            .extract_text(&[1])
            .unwrap()
            .contains("PASSWORD_ROUNDTRIP_MARKER")
    );
}

#[test]
fn async_render_pool_invalidates_stale_requests_and_serves_cache_hits() {
    let pool = AsyncRenderPool::new(1, 4, 8, 1024 * 1024);
    let bytes = Arc::new(sample_pdf());
    let request = |generation, page_index| RenderRequest {
        doc_id: 882,
        generation,
        page_index,
        scale: 0.5,
        priority: 1,
        pdf_bytes: Arc::clone(&bytes),
    };
    pool.invalidate_generation(882, 2);
    let stale = pool.submit(request(1, 0)).recv().unwrap();
    assert!(matches!(stale.result, Err(RenderError::Cancelled)));
    let current = pool.submit(request(2, 0)).recv().unwrap();
    assert!(current.result.is_ok());
    let key = RenderKey::new(882, 0, 0.5, 0);
    assert!(pool.cached(&key).is_some());
    assert!(pool.submit(request(2, 0)).recv().unwrap().result.is_ok());
    pool.invalidate_generation(882, 3);
    assert!(matches!(
        pool.submit(request(2, 1)).recv().unwrap().result,
        Err(RenderError::Cancelled)
    ));
}

#[test]
fn pkcs7_signature_round_trip_checks_field_certificate_and_tampering() {
    let root = std::env::temp_dir().join(format!(
        "rustbat-signing-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let key_path = root.join("key.pem");
    let cert_path = root.join("cert.pem");
    let output = match std::process::Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-keyout",
        ])
        .arg(&key_path)
        .args(["-out"])
        .arg(&cert_path)
        .args([
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=RustBat roundtrip test",
        ])
        .output()
    {
        Ok(out) => out,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!(
                "skipping openssl-generated E2E test (pure-Rust rcgen version runs in rustbat-signatures)"
            );
            let _ = std::fs::remove_dir_all(&root);
            return;
        }
        Err(err) => panic!("failed to invoke openssl: {err}"),
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let key = load_pkcs8_key_pem_or_der(&std::fs::read(&key_path).unwrap()).unwrap();
    let cert = load_cert_pem_or_der(&std::fs::read(&cert_path).unwrap()).unwrap();
    let signed = rustbat_signatures::sign_pdf_pkcs7(
        &sample_pdf(),
        &key,
        &cert,
        &SignatureMetadata {
            signer: "Roundtrip tester".into(),
            reason: None,
            location: None,
            timestamp_utc: "2026-01-01T00:00:00Z".into(),
        },
    )
    .unwrap();
    assert!(signed.windows(b"/FT /Sig".len()).any(|w| w == b"/FT /Sig"));
    assert!(
        signed
            .windows(b"/AcroForm".len())
            .any(|w| w == b"/AcroForm")
    );
    let report = verify_pdf_pkcs7(&signed).unwrap();
    assert!(report.signature_valid, "{}", report.detail);
    assert_eq!(report.signer_cert_der.as_deref(), Some(cert.as_slice()));
    let mut tampered = signed;
    tampered[10] ^= 1;
    let report = verify_pdf_pkcs7(&tampered).unwrap();
    assert!(!report.signature_valid);
    assert!(report.document_modified);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn merge_preserves_reversed_kids_order_and_inherited_page_attributes() {
    use lopdf::dictionary;
    let mut source = lopdf::Document::with_version("1.5");
    let pages_id = source.new_object_id();
    let font_id = source.add_object(lopdf::dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let inherited_resources = lopdf::dictionary! {
        "Font" => lopdf::dictionary! { "F1" => lopdf::Object::Reference(font_id) }
    };
    let make_page = |doc: &mut lopdf::Document, text: &str| {
        let content_id = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET").into_bytes(),
        ));
        doc.add_object(lopdf::dictionary! {
            "Type" => "Page", "Parent" => lopdf::Object::Reference(pages_id),
            "Contents" => lopdf::Object::Reference(content_id),
        })
    };
    let p_first = make_page(&mut source, "FIRST_BY_OBJECT_ID");
    let p_second = make_page(&mut source, "SECOND_BY_OBJECT_ID");
    let p_third = make_page(&mut source, "THIRD_BY_OBJECT_ID");
    assert!(p_third.0 > p_second.0 && p_second.0 > p_first.0);
    source.objects.insert(
        pages_id,
        lopdf::Object::Dictionary(lopdf::dictionary! {
            "Type" => "Pages",
            "Kids" => vec![
                lopdf::Object::Reference(p_third),
                lopdf::Object::Reference(p_second),
                lopdf::Object::Reference(p_first),
            ],
            "Count" => 3,
            "MediaBox" => vec![0.into(), 0.into(), 333.into(), 444.into()],
            "Resources" => inherited_resources,
        }),
    );
    let catalog_id = source.add_object(lopdf::dictionary! {
        "Type" => "Catalog", "Pages" => lopdf::Object::Reference(pages_id),
    });
    source
        .trailer
        .set("Root", lopdf::Object::Reference(catalog_id));
    let mut reversed = Vec::new();
    source.save_to(&mut reversed).unwrap();
    let merged = rustbat_convert::merge_pdfs(&[reversed, sample_pdf()]).unwrap();
    let doc = lopdf::Document::load_mem(&merged).unwrap();
    let actual: Vec<_> = doc.get_pages().into_values().collect();
    assert_eq!(actual.len(), 6);
    assert!(
        doc.extract_text(&[1])
            .unwrap()
            .contains("THIRD_BY_OBJECT_ID")
    );
    assert!(
        doc.extract_text(&[2])
            .unwrap()
            .contains("SECOND_BY_OBJECT_ID")
    );
    assert!(
        doc.extract_text(&[3])
            .unwrap()
            .contains("FIRST_BY_OBJECT_ID")
    );
    for page_id in actual.into_iter().take(3) {
        let page = doc.get_object(page_id).unwrap().as_dict().unwrap();
        assert_eq!(
            page.get(b"MediaBox").unwrap().as_array().unwrap(),
            &[0.into(), 0.into(), 333.into(), 444.into()]
        );
        assert!(page.get(b"Resources").is_ok());
    }
}

#[test]
fn ocr_text_layer_round_trips_into_search_index() {
    let path = disposable_pdf_path("ocr-search");
    let source = create_test_pdf("OCR round trip", &[("Scanned page", "")]).unwrap();
    let layer = rustbat_ocr::build_searchable_text_layer(
        612.0,
        792.0,
        &[rustbat_ocr::RecognizedWordBox {
            text: "OCR_EMBEDDED_MARKER".into(),
            x: 72.0,
            y: 700.0,
            width: 160.0,
            height: 18.0,
        }],
    )
    .unwrap();
    let searchable = rustbat_ocr::embed_text_layer_into_pdf(&source, 0, layer.as_bytes()).unwrap();
    atomic_file::write_validated(&path, &searchable, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    let text = reopened.extract_text(&[1]).unwrap();
    assert!(text.contains("OCR_EMBEDDED_MARKER"), "{text}");
    let index = DocumentSearchIndex::from_pages(vec![text]);
    assert!(
        !index
            .search(
                "OCR_EMBEDDED_MARKER",
                &SearchOptions::default(),
                &AtomicBool::new(false)
            )
            .unwrap()
            .is_empty()
    );
    remove_disposable_pdf(&path);
}

#[test]
fn pkcs7_report_classification_and_key_material_errors() {
    let report = verify_pdf_pkcs7(&sample_pdf()).unwrap();
    assert!(!report.signature_present);
    assert_eq!(
        classify_pkcs7_report(&report, false),
        rustbat_signatures::SignatureStatusCategory::UnableToVerify
    );
    assert!(load_pkcs8_key_pem_or_der(b"not a DER key").is_ok());
    assert!(
        load_pkcs8_key_pem_or_der(b"-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----")
            .is_err()
    );
    assert!(
        load_cert_pem_or_der(b"-----BEGIN PRIVATE KEY-----\nAA==\n-----END PRIVATE KEY-----")
            .is_err()
    );
}

fn disposable_pdf_path(label: &str) -> std::path::PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "rustbat-rt-{label}-{}-{nonce}.pdf",
        std::process::id()
    ))
}

#[test]
fn m9_editor_apis_history_atomic_save_and_reopen() {
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    let mut history = EditorHistory::new(8);
    let mut initial = Vec::new();
    doc.save_to(&mut initial).unwrap();
    history.push_bytes(initial);

    insert_text_box(
        &mut doc,
        0,
        72.0,
        650.0,
        "M9 annotation",
        14.0,
        [20, 40, 60],
    )
    .unwrap();
    duplicate_page(&mut doc, 0).unwrap();
    assert_eq!(doc.get_pages().len(), 4);
    delete_page(&mut doc, 3).unwrap();
    assert_eq!(doc.get_pages().len(), 3);
    add_watermark(
        &mut doc,
        "INTERNAL",
        WatermarkColor::Rgb([80, 90, 100]),
        18.0,
    )
    .unwrap();
    add_page_numbers(&mut doc, 1, 10.0).unwrap();
    insert_rgb_image_xobject(&mut doc, 0, 100.0, 100.0, 20.0, 20.0, 2, 2, &[255; 12]).unwrap();
    assert_eq!(extract_page_images(&doc, 0).unwrap()[0].width, 2);

    let mut edited = Vec::new();
    doc.save_to(&mut edited).unwrap();
    history.push_bytes(edited.clone());
    assert!(history.can_undo());
    let undo = history.undo().unwrap().to_vec();
    let undo_doc = lopdf::Document::load_mem(&undo).unwrap();
    assert_eq!(undo_doc.get_pages().len(), 3);
    assert!(history.can_redo());
    let redo = history.redo().unwrap().to_vec();
    let path = disposable_pdf_path("m9-editor");
    atomic_file::write_validated(&path, &redo, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    assert_eq!(reopened.get_pages().len(), 3);
    assert_eq!(extract_page_images(&reopened, 0).unwrap()[0].width, 2);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("pdf.bak"));
}

#[test]
fn security_scrub_metadata_roundtrips_through_atomic_save() {
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    let info_id = doc.add_object(
        lopdf::dictionary! { "Producer" => "RustBat test", "Title" => "Private title" },
    );
    doc.trailer.set("Info", lopdf::Object::Reference(info_id));
    scrub_metadata(&mut doc);
    assert!(!doc.trailer.has(b"Info"));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let path = disposable_pdf_path("security");
    atomic_file::write_validated(&path, &bytes, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    assert!(!reopened.trailer.has(b"Info"));
    let report = inspect_security(&reopened);
    assert!(!report.has_javascript && !report.has_launch_action);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("pdf.bak"));
}

#[test]
fn open_render_cache_and_cancel() {
    let bytes = sample_pdf();
    let doc = PdfDocument::from_bytes(bytes.clone(), None).unwrap();
    assert_eq!(doc.page_count(), 3);

    let cancel = AtomicBool::new(false);
    let page = PdfRenderer::render_page(doc.raw_bytes(), 0, 1.0, &cancel).unwrap();
    assert!(page.width > 0 && page.height > 0);
    assert_eq!(page.rgba.len(), (page.width * page.height * 4) as usize);

    let mut cache = BoundedRenderCache::new(4, page.byte_len() * 2);
    let key = RenderKey::new(1, 0, 1.0, 0);
    cache.insert(key, Arc::new(page));
    assert!(cache.get(&key).is_some());

    let cancelled = AtomicBool::new(true);
    let err = PdfRenderer::render_page(doc.raw_bytes(), 0, 1.0, &cancelled);
    assert!(matches!(err, Err(RenderError::Cancelled)));
}

#[test]
fn edit_save_atomic_and_reopen() {
    let bytes = sample_pdf();
    let mut doc = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(classify_page(&doc, 0), PageContentKind::EditableText);
    assert_eq!(rotate_page(&mut doc, 0, 90).unwrap(), 90);
    reverse_pages(&mut doc).unwrap();
    insert_blank_page(&mut doc, 1, 612.0, 792.0).unwrap();

    let mut saved = Vec::new();
    doc.save_to(&mut saved).unwrap();
    let path = std::env::temp_dir().join(format!("rustbat-rt-edit-{}.pdf", std::process::id()));
    atomic_file::write(&path, &saved).unwrap();

    let reopened = PdfDocument::open_file(&path, None).unwrap();
    assert_eq!(reopened.page_count(), 4);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("pdf.bak"));
}

#[test]
fn annotate_save_and_reopen_preserves_annots() {
    let bytes = sample_pdf();
    let mut doc = lopdf::Document::load_mem(&bytes).unwrap();
    let mut store = AnnotationStore::new();
    store.add(Annotation {
        id: "rt-1".into(),
        page_index: 0,
        kind: AnnotationKind::Highlight,
        rect: [72.0, 700.0, 240.0, 720.0],
        color_rgb: [1.0, 0.9, 0.2],
        author: "Tester".into(),
        contents: "Round-trip note".into(),
        opacity: 1.0,
        stroke_width: 1.0,
        resolved: false,
        replies: Vec::new(),
    });
    store.write_to_pdf(&mut doc).unwrap();

    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    let reopened = lopdf::Document::load_mem(&out).unwrap();
    let (_, page_id) = reopened.get_pages().into_iter().next().unwrap();
    let page = reopened.get_object(page_id).unwrap().as_dict().unwrap();
    assert!(page.get(b"Annots").unwrap().as_array().unwrap().len() == 1);
}

#[test]
fn replace_text_atomic_save_and_reopen() {
    let bytes = create_test_pdf("Text edit", &[("Before", "Before marker")]).unwrap();
    let mut doc = lopdf::Document::load_mem(&bytes).unwrap();
    let result = replace_page_text(&mut doc, 0, "Before", "After").unwrap();
    assert_eq!(result.occurrences, 2);

    let path = std::env::temp_dir().join(format!("rustbat-rt-text-{}.pdf", std::process::id()));
    let mut first_save = Vec::new();
    doc.save_to(&mut first_save).unwrap();
    atomic_file::write(&path, &first_save).unwrap();
    let mut edited = lopdf::Document::load(&path).unwrap();
    let extracted = edited.extract_text(&[1]).unwrap();
    assert!(extracted.contains("After"));
    assert!(!extracted.contains("Before"));

    let replacement = replace_page_text(&mut edited, 0, "After", "Saved").unwrap();
    assert_eq!(replacement.occurrences, 2);
    let mut second_save = Vec::new();
    edited.save_to(&mut second_save).unwrap();
    atomic_file::write_validated(&path, &second_save, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    let extracted = reopened.extract_text(&[1]).unwrap();
    assert!(extracted.contains("Saved"));
    assert!(!extracted.contains("After"));
    assert_eq!(
        std::fs::read(path.with_extension("pdf.bak")).unwrap(),
        first_save
    );
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(
        std::env::temp_dir().join(format!("rustbat-rt-text-{}.pdf.bak", std::process::id())),
    );
}

#[test]
fn split_convert_search_security_and_digest_roundtrip() {
    let bytes = sample_pdf();
    let doc = PdfDocument::from_bytes(bytes.clone(), None).unwrap();

    // Split
    let split = split_pdf_range(&bytes, 1, 1).unwrap();
    assert_eq!(
        PdfDocument::from_bytes(split, None).unwrap().page_count(),
        1
    );

    // Convert
    let md = export_markdown(&doc).unwrap();
    assert!(md.contains("## Page 1"));
    let txt = export_plain_text(&doc).unwrap();
    assert!(txt.contains("Chapter One"));
    let cancel = AtomicBool::new(false);
    let png = export_page_png(doc.raw_bytes(), 0, 1.0, &cancel).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Forms JSON export (valid empty array on plain PDF)
    let json = export_fields_json(doc.lopdf()).unwrap();
    assert_eq!(json.trim(), "[]");

    // Search
    let pages = doc.extract_all_text().unwrap();
    let idx = DocumentSearchIndex::from_pages(pages);
    let hits = idx
        .search("Chapter", &SearchOptions::default(), &cancel)
        .unwrap();
    assert_eq!(hits.len(), 3);
    let cmds = vec![CommandItem {
        id: "open".into(),
        title: "Open file".into(),
        category: "File".into(),
        shortcut: Some("Ctrl+O".into()),
    }];
    assert_eq!(rank_commands("opn", &cmds)[0].0.id, "open");

    // Security & Digest
    let report = inspect_security(doc.lopdf());
    assert!(!report.has_javascript && !report.has_launch_action);
    let mut scrubbed = lopdf::Document::load_mem(&bytes).unwrap();
    scrub_metadata(&mut scrubbed);
    assert!(!scrubbed.trailer.has(b"Info"));
    assert!(verify_text_removed(&bytes, "NON_EXISTENT_SECRET").is_ok());

    let digest = sha256_hex(&bytes);
    assert_eq!(
        verify_digest(&bytes, &digest),
        VerificationStatus::DigestMatches
    );
}

#[test]
fn storage_recovery_roundtrip() {
    let db_path =
        std::env::temp_dir().join(format!("rustbat-rt-storage-{}.redb", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let db = rustbat_storage::open(&db_path).unwrap();
    db.record_open("C:/fixtures/demo.pdf", "Demo").unwrap();
    db.set_starred("C:/fixtures/demo.pdf", true).unwrap();
    let session = rustbat_storage::SessionState {
        document_paths: vec![
            "C:/fixtures/demo.pdf".into(),
            "C:/fixtures/second.pdf".into(),
        ],
        active_document: 1,
    };
    db.save_session_state(&session).unwrap();
    assert_eq!(db.recents(5).unwrap().len(), 1);
    assert!(db.is_starred("C:/fixtures/demo.pdf").unwrap());
    assert_eq!(db.session_state().unwrap(), Some(session));
    let _ = std::fs::remove_file(&db_path);
}

#[test]
fn wave15_conversion_exports_and_compression_roundtrip() {
    let bytes = sample_pdf();
    let doc = PdfDocument::from_bytes(bytes.clone(), None).unwrap();

    let docx = export_docx(&doc).unwrap();
    assert!(docx.starts_with(b"PK\x03\x04"));
    let xlsx = export_xlsx(&doc).unwrap();
    assert!(xlsx.starts_with(b"PK\x03\x04"));
    let pptx = export_pptx(&doc).unwrap();
    assert!(pptx.starts_with(b"PK\x03\x04"));
    let html = export_html(&doc).unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("Chapter One"));
    let svg = export_svg(&doc, 0).unwrap();
    assert!(svg.starts_with("<svg "));
    assert!(svg.contains("Chapter One"));

    for profile in [CompressionProfile::Standard, CompressionProfile::Aggressive] {
        let compressed = compress_pdf_with_profile(&bytes, profile).unwrap();
        let reopened = PdfDocument::from_bytes(compressed, None).unwrap();
        assert_eq!(reopened.page_count(), 3);
        assert!(reopened.extract_all_text().unwrap()[0].contains("Chapter One"));
    }
}

#[test]
fn wave15_forms_flatten_save_and_reload() {
    let path = disposable_pdf_path("wave15-forms");
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    add_form_field(
        &mut doc,
        0,
        "customer_name",
        FormFieldKind::Text,
        [72.0, 600.0, 240.0, 624.0],
        "Initial",
    )
    .unwrap();
    add_form_field(
        &mut doc,
        0,
        "approved",
        FormFieldKind::Checkbox,
        [260.0, 600.0, 280.0, 620.0],
        "Off",
    )
    .unwrap();
    set_form_field_value(&mut doc, "customer_name", "Ada Lovelace").unwrap();
    set_form_field_value(&mut doc, "approved", "Yes").unwrap();
    let fields = list_fields(&doc);
    assert_eq!(fields.len(), 2);
    assert_eq!(
        fields
            .iter()
            .find(|f| f.name == "customer_name")
            .unwrap()
            .value,
        "Ada Lovelace"
    );
    assert_eq!(
        fields.iter().find(|f| f.name == "approved").unwrap().value,
        "Yes"
    );

    flatten_form_fields(&mut doc).unwrap();
    assert!(list_fields(&doc).is_empty());
    atomic_file::write_validated(&path, &save_document(&doc), |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    assert!(reopened.catalog().unwrap().get(b"AcroForm").is_err());
    assert_eq!(reopened.get_pages().len(), 3);
    remove_disposable_pdf(&path);
}

#[test]
fn wave15_redaction_survives_save_and_reload() {
    let path = disposable_pdf_path("wave15-redaction");
    let original =
        create_test_pdf("Redaction", &[("Private", "SECRET_TOKEN must disappear")]).unwrap();
    let redacted = redact_text_in_pdf(&original, "SECRET_TOKEN").unwrap();
    verify_text_removed(&redacted, "SECRET_TOKEN").unwrap();
    atomic_file::write_validated(&path, &redacted, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reloaded = std::fs::read(&path).unwrap();
    verify_text_removed(&reloaded, "SECRET_TOKEN").unwrap();
    let reopened = PdfDocument::from_bytes(reloaded, None).unwrap();
    assert!(
        !reopened
            .extract_all_text()
            .unwrap()
            .join(" ")
            .contains("SECRET_TOKEN")
    );
    remove_disposable_pdf(&path);
}

#[test]
fn wave25_flatten_form_appearance_and_keep_other_annotations_after_reload() {
    let path = disposable_pdf_path("wave25-flatten");
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    add_form_field(
        &mut doc,
        0,
        "customer_name",
        FormFieldKind::Text,
        [72.0, 600.0, 260.0, 628.0],
        "Initial",
    )
    .unwrap();
    add_form_field(
        &mut doc,
        0,
        "approved",
        FormFieldKind::Checkbox,
        [280.0, 600.0, 304.0, 624.0],
        "Off",
    )
    .unwrap();
    set_form_field_value(&mut doc, "customer_name", "Ada Lovelace").unwrap();
    set_form_field_value(&mut doc, "approved", "Yes").unwrap();
    let mut annotations = AnnotationStore::new();
    annotations.add(wave15_annotation("keep-me", AnnotationKind::Highlight));
    annotations.write_to_pdf(&mut doc).unwrap();

    flatten_form_fields(&mut doc).unwrap();
    assert!(list_fields(&doc).is_empty());
    atomic_file::write_validated(&path, &save_document(&doc), |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    assert!(reopened.catalog().unwrap().get(b"AcroForm").is_err());
    let text = reopened.extract_text(&[1]).unwrap();
    assert!(
        text.contains("Ada Lovelace"),
        "flattened text field should be visible in page content: {text}"
    );
    assert!(
        text.contains("[X]"),
        "checked value should be drawn as visible page text: {text}"
    );
    let (_, page_id) = reopened.get_pages().into_iter().next().unwrap();
    let page = reopened.get_object(page_id).unwrap().as_dict().unwrap();
    let annots = page.get(b"Annots").unwrap().as_array().unwrap();
    assert_eq!(
        annots.len(),
        1,
        "unrelated highlight annotation survives flattening"
    );
    assert_eq!(
        read_annotations_from_pdf(&reopened, 0).unwrap()[0].id,
        "keep-me"
    );
    remove_disposable_pdf(&path);
}

#[test]
fn wave25_editor_text_crop_and_font_inspection_roundtrip() {
    let path = disposable_pdf_path("wave25-editor");
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    insert_multiline_text_box(
        &mut doc,
        0,
        72.0,
        560.0,
        180.0,
        "Wave 25 multiline\nsecond line",
        12.0,
        [20, 40, 60],
        1.25,
    )
    .unwrap();
    let spans = extract_text_spans(&doc, 0).unwrap();
    assert!(
        spans
            .iter()
            .any(|span| span.text.contains("Wave 25 multiline"))
    );
    assert!(spans.iter().any(|span| span.text.contains("second line")));
    set_page_crop_box(&mut doc, 0, [10.0, 20.0, 500.0, 700.0]).unwrap();
    let fonts = inspect_page_fonts(&doc, 0).unwrap();
    assert!(!fonts.fonts.is_empty());
    assert!(fonts.fonts.iter().any(|font| font.subtype == "Type1"));
    atomic_file::write_validated(&path, &save_document(&doc), |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    let (_, page_id) = reopened.get_pages().into_iter().next().unwrap();
    let crop = reopened
        .get_object(page_id)
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"CropBox")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(crop.len(), 4);
    assert_eq!(crop[0].as_float().unwrap(), 10.0);
    assert_eq!(
        extract_text_spans(&reopened, 0)
            .unwrap()
            .iter()
            .filter(
                |span| span.text.contains("Wave 25 multiline") || span.text.contains("second line")
            )
            .count(),
        2
    );
    assert!(!inspect_page_fonts(&reopened, 0).unwrap().fonts.is_empty());
    remove_disposable_pdf(&path);
}

#[test]
fn wave25_office_range_exports_contain_page_and_table_structure() {
    let bytes = create_test_pdf(
        "Office range",
        &[
            ("First page", "First page marker\nName    Score\nAda    98"),
            ("Second page", "Second page marker\nGrace    100"),
            ("Third page", "Third page marker"),
        ],
    )
    .unwrap();
    let doc = PdfDocument::from_bytes(bytes, None).unwrap();
    let docx = zip_entry(
        &export_docx_range(&doc, ExportRange::Range(0, 0)).unwrap(),
        "word/document.xml",
    );
    assert!(docx.contains("w:pgSz"));
    assert!(docx.contains("w:tbl") && docx.contains("Ada") && docx.contains("98"));
    assert!(!docx.contains("Second page marker"));
    let xlsx = zip_entry(
        &export_xlsx_range(&doc, ExportRange::Range(1, 1)).unwrap(),
        "xl/worksheets/sheet1.xml",
    );
    assert!(
        xlsx.contains("<c r=\"A") && xlsx.contains("<c r=\"B"),
        "detected columns should occupy separate cells: {xlsx}"
    );
    assert!(xlsx.contains("Second page marker"));
    assert!(!xlsx.contains("First page marker") && !xlsx.contains("Third page marker"));
    let pptx = zip_entry(
        &export_pptx_range(&doc, ExportRange::Range(2, 2)).unwrap(),
        "ppt/slides/slide1.xml",
    );
    assert!(pptx.contains("Third page marker"));
    assert!(!pptx.contains("First page marker") && !pptx.contains("Second page marker"));
}

#[test]
fn wave25_sanitize_and_multi_term_redaction_survive_reload() {
    let path = disposable_pdf_path("wave25-security");
    let mut doc = lopdf::Document::load_mem(
        &create_test_pdf(
            "Security",
            &[("Private page", "ALPHA_SECRET and BETA_SECRET must go")],
        )
        .unwrap(),
    )
    .unwrap();
    let info = doc.add_object(lopdf::dictionary! { "Title" => "PRIVATE_INFO_MARKER" });
    doc.trailer.set("Info", lopdf::Object::Reference(info));
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_object_mut(root)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set(
            "OpenAction",
            lopdf::dictionary! { "S" => "JavaScript", "JS" => "ACTIVE_ACTION_MARKER" },
        );
    let sanitized = sanitize_document(&save_document(&doc)).unwrap();
    atomic_file::write_validated(&path, &sanitized, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let clean = lopdf::Document::load(&path).unwrap();
    assert!(!clean.trailer.has(b"Info"));
    let catalog = clean.catalog().unwrap();
    assert!(catalog.get(b"OpenAction").is_err());
    let clean_bytes = std::fs::read(&path).unwrap();
    for marker in ["PRIVATE_INFO_MARKER", "ACTIVE_ACTION_MARKER"] {
        assert!(!String::from_utf8_lossy(&clean_bytes).contains(marker));
    }
    let redacted =
        redact_terms_in_pdf(&sample_pdf_with_secrets(), &["ALPHA_SECRET", "BETA_SECRET"]).unwrap();
    atomic_file::write_validated(&path, &redacted, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reloaded = std::fs::read(&path).unwrap();
    verify_text_removed(&reloaded, "ALPHA_SECRET").unwrap();
    verify_text_removed(&reloaded, "BETA_SECRET").unwrap();
    remove_disposable_pdf(&path);
}

fn sample_pdf_with_secrets() -> Vec<u8> {
    create_test_pdf(
        "Secret fixture",
        &[("Private", "ALPHA_SECRET and BETA_SECRET")],
    )
    .unwrap()
}

#[test]
fn wave25_printer_rejects_empty_pages_and_zero_copies_without_printing() {
    use rustbat_platform::{PrintOptions, print_png_pages_to_windows_printer};
    let empty = print_png_pages_to_windows_printer(&[], &PrintOptions::default(), None);
    assert!(
        matches!(empty, Err(rustbat_platform::PlatformError::Io(ref e)) if e.kind() == std::io::ErrorKind::InvalidInput)
    );
    let pages = [rustbat_platform::PrintPageImage {
        png_bytes: b"\x89PNG\r\n\x1a\nfixture".to_vec(),
    }];
    let opts = PrintOptions {
        copies: 0,
        ..PrintOptions::default()
    };
    let zero_copies = print_png_pages_to_windows_printer(&pages, &opts, None);
    assert!(
        matches!(zero_copies, Err(rustbat_platform::PlatformError::Io(ref e)) if e.kind() == std::io::ErrorKind::InvalidInput)
    );
}

fn zip_entry(bytes: &[u8], target: &str) -> String {
    let mut at = 0;
    while at + 30 <= bytes.len() && bytes[at..at + 4] == *b"PK\x03\x04" {
        let name_len = u16::from_le_bytes([bytes[at + 26], bytes[at + 27]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[at + 28], bytes[at + 29]]) as usize;
        let size = u32::from_le_bytes([
            bytes[at + 18],
            bytes[at + 19],
            bytes[at + 20],
            bytes[at + 21],
        ]) as usize;
        let name_start = at + 30;
        let data_start = name_start + name_len + extra_len;
        let name = String::from_utf8_lossy(&bytes[name_start..name_start + name_len]);
        if name == target {
            return String::from_utf8_lossy(&bytes[data_start..data_start + size]).into_owned();
        }
        at = data_start + size;
    }
    panic!("ZIP entry {target} missing")
}

#[test]
fn wave15_annotation_subtypes_replies_and_resolved_roundtrip() {
    let path = disposable_pdf_path("wave15-annotations");
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    let mut store = AnnotationStore::new();
    let mut highlight = wave15_annotation("highlight", AnnotationKind::Highlight);
    highlight.add_reply(CommentReply {
        author: "Reviewer B".into(),
        text: "Checked this passage".into(),
        timestamp: "2026-12-25T12:00:00Z".into(),
    });
    highlight.resolve();
    store.add(highlight);
    for (id, kind) in [
        ("square", AnnotationKind::Square),
        ("circle", AnnotationKind::Circle),
        ("ink", AnnotationKind::Ink),
        ("stamp", AnnotationKind::Stamp),
    ] {
        store.add(wave15_annotation(id, kind));
    }
    store.write_to_pdf(&mut doc).unwrap();
    atomic_file::write_validated(&path, &save_document(&doc), |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    let annotations = read_annotations_from_pdf(&reopened, 0).unwrap();
    assert_eq!(annotations.len(), 5);
    for kind in [
        AnnotationKind::Highlight,
        AnnotationKind::Square,
        AnnotationKind::Circle,
        AnnotationKind::Ink,
        AnnotationKind::Stamp,
    ] {
        assert!(annotations.iter().any(|annotation| annotation.kind == kind));
    }
    let highlight = annotations
        .iter()
        .find(|annotation| annotation.id == "highlight")
        .unwrap();
    assert!(highlight.resolved);
    assert_eq!(highlight.replies.len(), 1);
    assert_eq!(highlight.replies[0].text, "Checked this passage");
    remove_disposable_pdf(&path);
}

#[test]
fn wave15_recovery_snapshot_full_lifecycle() {
    let db_path = disposable_pdf_path("wave15-recovery").with_extension("redb");
    let pdf_bytes = sample_pdf();
    let db = rustbat_storage::open(&db_path).unwrap();
    let saved = db
        .save_recovery_snapshot("doc-wave15", "C:/fixtures/original.pdf", &pdf_bytes)
        .unwrap();
    assert_eq!(saved.pdf_bytes, pdf_bytes);
    let listed = db.list_recovery_snapshots().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].doc_id, "doc-wave15");
    let loaded = db.load_recovery_snapshot("doc-wave15").unwrap().unwrap();
    assert_eq!(loaded.pdf_bytes, pdf_bytes);
    assert_eq!(loaded.original_path, "C:/fixtures/original.pdf");
    assert!(db.remove_recovery_snapshot("doc-wave15").unwrap());
    assert!(db.load_recovery_snapshot("doc-wave15").unwrap().is_none());
    assert!(!db.remove_recovery_snapshot("doc-wave15").unwrap());
    drop(db);
    let _ = std::fs::remove_file(&db_path);
}

#[test]
fn wave15_digest_record_detects_tampering() {
    let bytes = sample_pdf();
    let record = sign_digest_record(
        &bytes,
        SignatureMetadata {
            signer: "Round-trip tester".into(),
            reason: Some("Integration test".into()),
            location: Some("Local".into()),
            timestamp_utc: "2026-12-25T12:00:00Z".into(),
        },
    );
    assert_eq!(
        verify_digest_record(&bytes, &record),
        VerificationStatus::DigestMatches
    );
    let mut tampered = bytes.clone();
    tampered.extend_from_slice(b"tamper");
    assert_eq!(
        verify_digest_record(&tampered, &record),
        VerificationStatus::DocumentModified
    );
}

#[test]
fn wave35_docx_range_round_trip_preserves_extracted_text() {
    let path = disposable_pdf_path("wave35-docx");
    let source = create_test_pdf(
        "Wave 35 DOCX",
        &[("Round trip", "DOCX_ROUNDTRIP_MARKER survives conversion")],
    )
    .unwrap();
    let source_doc = PdfDocument::from_bytes(source, None).unwrap();
    let docx = export_docx_range(&source_doc, ExportRange::Range(0, 0)).unwrap();
    let returned = import_docx_to_pdf(&docx).unwrap();
    atomic_file::write_validated(&path, &returned, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    let text = reopened.extract_text(&[1]).unwrap();
    assert!(text.contains("DOCX_ROUNDTRIP_MARKER"), "{text}");
    assert!(text.contains("survives conversion"), "{text}");
    remove_disposable_pdf(&path);
}

#[test]
fn wave35_multisheet_xlsx_preserves_numeric_cell_type() {
    let bytes = import_txt_to_pdf("Wave 35 XLSX", "98\u{c}100").unwrap();
    let doc = PdfDocument::from_bytes(bytes, None).unwrap();
    let workbook = export_xlsx_multisheet(&doc, ExportRange::All).unwrap();
    let workbook_xml = zip_entry(&workbook, "xl/workbook.xml");
    assert!(workbook_xml.contains("name=\"Page 1\"") && workbook_xml.contains("name=\"Page 2\""));
    let sheet = zip_entry(&workbook, "xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains("t=\"n\"") && sheet.contains("<v>98</v>"),
        "{sheet}"
    );
    let second_sheet = zip_entry(&workbook, "xl/worksheets/sheet2.xml");
    assert!(second_sheet.contains("t=\"n\"") && second_sheet.contains("<v>100</v>"));
}

#[test]
fn wave35_text_and_markdown_imports_reopen_from_disposable_pdfs() {
    for (label, bytes, expected) in [
        (
            "txt",
            import_txt_to_pdf("Wave 35 text", "TXT_IMPORT_MARKER plain text").unwrap(),
            "TXT_IMPORT_MARKER",
        ),
        (
            "markdown",
            import_markdown_to_pdf("Wave 35 markdown", "# MD_IMPORT_MARKER\nReadable source")
                .unwrap(),
            "MD_IMPORT_MARKER",
        ),
    ] {
        let path = disposable_pdf_path(&format!("wave35-{label}"));
        atomic_file::write_validated(&path, &bytes, |temp| {
            lopdf::Document::load(temp)
                .map(|_| ())
                .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
        })
        .unwrap();
        let reopened = lopdf::Document::load(&path).unwrap();
        assert!(reopened.extract_text(&[1]).unwrap().contains(expected));
        remove_disposable_pdf(&path);
    }
}

#[test]
fn wave35_split_tj_redaction_and_risk_report_round_trip() {
    let path = disposable_pdf_path("wave35-redaction");
    let mut doc = lopdf::Document::load_mem(
        &create_test_pdf("Wave 35 redaction", &[("Private", "placeholder")]).unwrap(),
    )
    .unwrap();
    let page_id = *doc.get_pages().values().next().unwrap();
    let content = lopdf::content::Content {
        operations: vec![
            lopdf::content::Operation::new("BT", vec![]),
            lopdf::content::Operation::new(
                "TJ",
                vec![lopdf::Object::Array(vec![
                    lopdf::Object::string_literal("SPLIT_SE"),
                    (-25).into(),
                    lopdf::Object::string_literal("CRET_TOKEN"),
                ])],
            ),
            lopdf::content::Operation::new("ET", vec![]),
        ],
    };
    let stream = doc.add_object(lopdf::Stream::new(
        lopdf::Dictionary::new(),
        content.encode().unwrap(),
    ));
    doc.get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Contents", lopdf::Object::Reference(stream));
    let original = save_document(&doc);
    let clean = redact_text_in_pdf(&original, "SPLIT_SECRET_TOKEN").unwrap();
    let clean_doc = lopdf::Document::load_mem(&clean).unwrap();
    let risks = inspect_redaction_risks(&clean_doc);
    assert!(risks.pages_with_images.is_empty());
    assert!(risks.pages_with_composite_fonts.is_empty());
    atomic_file::write_validated(&path, &clean, |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    verify_text_removed(&std::fs::read(&path).unwrap(), "SPLIT_SECRET_TOKEN").unwrap();
    remove_disposable_pdf(&path);
}

#[test]
fn wave35_winansi_styled_text_and_font_tounicode_round_trip() {
    let path = disposable_pdf_path("wave35-winansi");
    assert_eq!(
        encode_winansi("café — €").unwrap(),
        vec![99, 97, 102, 0xe9, 32, 0x97, 32, 0x80]
    );
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    insert_multiline_text_box_styled(
        &mut doc,
        0,
        48.0,
        540.0,
        200.0,
        "café — €\nSTYLED_TEXT_MARKER",
        12.0,
        [30, 60, 90],
        1.25,
        TextAlign::Left,
        0.0,
    )
    .unwrap();
    let fonts = inspect_page_fonts(&doc, 0).unwrap();
    let helvetica = fonts.fonts.iter().find(|font| font.name == "F1").unwrap();
    assert!(!helvetica.has_tounicode_cmap);
    atomic_file::write_validated(&path, &save_document(&doc), |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    let spans = extract_text_spans(&reopened, 0).unwrap();
    assert!(
        spans
            .iter()
            .any(|span| span.text.contains("STYLED_TEXT_MARKER"))
    );
    assert!(
        inspect_page_fonts(&reopened, 0)
            .unwrap()
            .fonts
            .iter()
            .any(|font| font.name == "F1" && !font.has_tounicode_cmap)
    );
    remove_disposable_pdf(&path);
}

#[test]
fn wave35_annotation_edits_duplicate_undo_redo_and_pdf_round_trip() {
    let path = disposable_pdf_path("wave35-annotations");
    let mut store = AnnotationStore::new();
    store.add(wave15_annotation("wave35-note", AnnotationKind::Square));
    assert!(store.move_annotation("wave35-note", 10.0, -5.0));
    assert!(store.resize_annotation("wave35-note", [90.0, 680.0, 270.0, 710.0]));
    assert!(store.recolor_annotation("wave35-note", [0.9, 0.1, 0.2]));
    assert!(store.duplicate_annotation("wave35-note", [12.0, 8.0]));
    assert_eq!(store.list().len(), 2);
    assert!(store.undo());
    assert_eq!(store.list().len(), 1);
    assert!(store.redo());
    let edited = store
        .list()
        .iter()
        .find(|annotation| annotation.id == "wave35-note")
        .unwrap();
    assert_eq!(edited.rect, [90.0, 680.0, 270.0, 710.0]);
    assert_eq!(edited.color_rgb, [0.9, 0.1, 0.2]);
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    store.write_to_pdf(&mut doc).unwrap();
    atomic_file::write_validated(&path, &save_document(&doc), |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    let annotations = read_annotations_from_pdf(&reopened, 0).unwrap();
    assert_eq!(annotations.len(), 2);
    let original = annotations
        .iter()
        .find(|annotation| annotation.id == "wave35-note")
        .unwrap();
    assert_eq!(original.rect, [90.0, 680.0, 270.0, 710.0]);
    assert_eq!(original.color_rgb, [0.9, 0.1, 0.2]);
    assert!(
        annotations
            .iter()
            .any(|annotation| annotation.id == "wave35-note-copy")
    );
    remove_disposable_pdf(&path);
}

fn save_document(doc: &lopdf::Document) -> Vec<u8> {
    let mut doc = doc.clone();
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn remove_disposable_pdf(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("pdf.bak"));
}

#[test]
fn wave36_platform_page_ranges_and_print_defaults_are_validated() {
    use rustbat_platform::{DuplexMode, PaperSize, PrintOptions, parse_page_range};
    assert_eq!(parse_page_range("", 4).unwrap(), vec![1, 2, 3, 4]);
    assert_eq!(parse_page_range("2, 4-5", 5).unwrap(), vec![2, 4, 5]);
    for invalid in ["0", "1-0", "4-2", "1,", "x", "1-6"] {
        assert!(parse_page_range(invalid, 5).is_err(), "accepted {invalid}");
    }
    let defaults = PrintOptions::default();
    assert_eq!(defaults.copies, 1);
    assert_eq!(defaults.paper_size, PaperSize::Letter);
    assert_eq!(defaults.duplex_mode, DuplexMode::Simplex);
    assert!(!defaults.duplex && defaults.fit_to_page);
    assert_eq!(PaperSize::Legal.win32_dm_paper_size(), 5);
    assert_eq!(PaperSize::A4.win32_dm_paper_size(), 9);
    assert_eq!(PaperSize::A3.win32_dm_paper_size(), 8);
    assert_eq!(DuplexMode::LongEdge.win32_dm_duplex(), 2);
    assert_eq!(DuplexMode::ShortEdge.win32_dm_duplex(), 3);
}

#[test]
fn wave36_all_form_kinds_flatten_and_keep_unrelated_annotations() {
    let path = disposable_pdf_path("wave36-forms");
    let mut doc = lopdf::Document::load_mem(&sample_pdf()).unwrap();
    add_form_field(
        &mut doc,
        0,
        "multiline",
        FormFieldKind::Text,
        [72.0, 600.0, 260.0, 640.0],
        "old",
    )
    .unwrap();
    add_form_field(
        &mut doc,
        0,
        "check",
        FormFieldKind::Checkbox,
        [270.0, 600.0, 292.0, 622.0],
        "Off",
    )
    .unwrap();
    add_form_field(
        &mut doc,
        0,
        "choice",
        FormFieldKind::Radio,
        [300.0, 600.0, 322.0, 622.0],
        "Off",
    )
    .unwrap();
    add_form_field(
        &mut doc,
        0,
        "format",
        FormFieldKind::Dropdown,
        [330.0, 600.0, 430.0, 624.0],
        "old",
    )
    .unwrap();
    set_form_field_value(&mut doc, "multiline", "line one\nline two").unwrap();
    set_form_field_value(&mut doc, "check", "Yes").unwrap();
    set_form_field_value(&mut doc, "choice", "ChoiceA").unwrap();
    set_form_field_value(&mut doc, "format", "Ch & <value>").unwrap();
    set_form_field_value(&mut doc, "format", "Chosen option").unwrap();
    let unrelated = doc.add_object(lopdf::dictionary! {"Type" => "Annot", "Subtype" => "Text", "Contents" => "KEEP_UNRELATED_ANNOT"});
    let page_id = *doc.get_pages().values().next().unwrap();
    doc.get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .get_mut(b"Annots")
        .unwrap()
        .as_array_mut()
        .unwrap()
        .push(lopdf::Object::Reference(unrelated));
    flatten_form_fields(&mut doc).unwrap();
    atomic_file::write_validated(&path, &save_document(&doc), |temp| {
        lopdf::Document::load(temp)
            .map(|_| ())
            .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
    })
    .unwrap();
    let reopened = lopdf::Document::load(&path).unwrap();
    assert!(list_fields(&reopened).is_empty());
    let page = reopened.get_object(page_id).unwrap().as_dict().unwrap();
    let annots = page.get(b"Annots").unwrap().as_array().unwrap();
    assert!(
        annots
            .iter()
            .any(|a| a.as_reference().ok() == Some(unrelated))
    );
    let text = reopened.extract_text(&[1]).unwrap();
    for marker in ["line one", "line two", "[X]", "Chosen option"] {
        assert!(text.contains(marker), "missing {marker}: {text}");
    }
    remove_disposable_pdf(&path);
}

fn assert_xml_balanced(xml: &str) {
    let mut stack: Vec<&str> = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('>') else {
            panic!("unterminated XML tag")
        };
        let tag = rest[..end].trim();
        rest = &rest[end + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(close) = tag.strip_prefix('/') {
            assert_eq!(stack.pop(), Some(close.trim()), "unbalanced XML: {xml}");
        } else if !tag.ends_with('/') {
            stack.push(tag.split_whitespace().next().unwrap());
        }
    }
    assert!(stack.is_empty(), "unclosed XML elements: {stack:?}");
}

#[test]
fn wave36_office_exports_have_well_formed_escaped_multpage_xml() {
    let bytes = create_test_pdf(
        "Export",
        &[
            ("First", "A & B <C> \"quoted\""),
            ("Second", "PAGE_TWO_MARKER"),
        ],
    )
    .unwrap();
    let doc = PdfDocument::from_bytes(bytes, None).unwrap();
    for (archive, entries) in [
        (
            export_docx(&doc).unwrap(),
            vec![
                "word/document.xml",
                "word/styles.xml",
                "[Content_Types].xml",
            ],
        ),
        (
            export_xlsx_multisheet(&doc, ExportRange::All).unwrap(),
            vec![
                "xl/workbook.xml",
                "xl/worksheets/sheet1.xml",
                "xl/worksheets/sheet2.xml",
                "[Content_Types].xml",
            ],
        ),
        (
            export_pptx(&doc).unwrap(),
            vec![
                "ppt/presentation.xml",
                "ppt/slides/slide1.xml",
                "ppt/slides/slide2.xml",
                "[Content_Types].xml",
            ],
        ),
    ] {
        for entry in entries {
            let xml = zip_entry(&archive, entry);
            assert!(!xml.is_empty(), "missing {entry}");
            assert_xml_balanced(&xml);
        }
        let all = String::from_utf8_lossy(&archive);
        assert!(
            all.contains("A &amp; B &lt;C&gt;"),
            "export did not escape XML text"
        );
        assert!(all.contains("PAGE_TWO_MARKER"), "second page was omitted");
    }
}

#[test]
fn wave36_winansi_octal_redaction_and_xmp_sanitization_leave_no_dangling_refs() {
    let mut doc = lopdf::Document::load_mem(
        &create_test_pdf("Security", &[("Private", "PLACEHOLDER")]).unwrap(),
    )
    .unwrap();
    let page_id = *doc.get_pages().values().next().unwrap();
    let stream = doc.add_object(lopdf::Stream::new(
        lopdf::Dictionary::new(),
        b"BT\n(OCTAL\\137SECRET) Tj\nET".to_vec(),
    ));
    doc.get_object_mut(page_id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Contents", lopdf::Object::Reference(stream));
    let xmp = doc.add_object(lopdf::Stream::new(
        lopdf::dictionary! {"Type" => "Metadata", "Subtype" => "XML"},
        b"<x:xmpmeta>PRIVATE_XMP_MARKER</x:xmpmeta>".to_vec(),
    ));
    doc.catalog_mut()
        .unwrap()
        .set("Metadata", lopdf::Object::Reference(xmp));
    let clean = sanitize_document(&save_document(&doc)).unwrap();
    let clean = redact_text_in_pdf(&clean, "OCTAL_SECRET").unwrap();
    verify_text_removed(&clean, "OCTAL_SECRET").unwrap();
    let reopened = lopdf::Document::load_mem(&clean).unwrap();
    assert!(reopened.catalog().unwrap().get(b"Metadata").is_err());
    assert!(reopened.trailer.get(b"Info").is_err());
    for object in reopened.objects.values() {
        if let Ok(dict) = object.as_dict() {
            for (_, value) in dict.iter() {
                if let Ok(id) = value.as_reference() {
                    assert!(
                        reopened.objects.contains_key(&id),
                        "dangling reference {id:?}"
                    );
                }
            }
        }
    }
    assert!(!String::from_utf8_lossy(&clean).contains("PRIVATE_XMP_MARKER"));
}

#[test]
fn wave36_ocr_model_pair_import_verifies_hashes_and_cleans_mismatch() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "rustbat-roundtrip-ocr-{}-{nonce}",
        std::process::id()
    ));
    let src = root.join("source");
    let dest = root.join("installed");
    std::fs::create_dir_all(&src).unwrap();
    let det = src.join("det.rten");
    let rec = src.join("rec.rten");
    std::fs::write(&det, b"detection fixture").unwrap();
    std::fs::write(&rec, b"recognition fixture").unwrap();
    let det_hash = sha256_hex(b"detection fixture");
    let rec_hash = sha256_hex(b"recognition fixture");
    let status =
        rustbat_ocr::import_model_pair_to_dir(&det, &rec, &dest, &det_hash, &rec_hash).unwrap();
    assert!(status.pair_integrity_matches);
    assert_eq!(
        std::fs::read(dest.join("det.rten")).unwrap(),
        b"detection fixture"
    );
    assert_eq!(
        std::fs::read(dest.join("rec.rten")).unwrap(),
        b"recognition fixture"
    );
    let failed = root.join("failed");
    assert!(rustbat_ocr::import_model_pair_to_dir(&det, &rec, &failed, "bad", &rec_hash).is_err());
    assert!(!failed.exists() || std::fs::read_dir(&failed).unwrap().next().is_none());
    std::fs::remove_dir_all(root).unwrap();
}

fn wave15_annotation(id: &str, kind: AnnotationKind) -> Annotation {
    Annotation {
        id: id.into(),
        page_index: 0,
        kind,
        rect: [72.0, 700.0, 240.0, 720.0],
        color_rgb: [0.2, 0.4, 0.8],
        author: "Wave 15 tester".into(),
        contents: format!("{id} annotation"),
        opacity: 0.9,
        stroke_width: 2.0,
        resolved: false,
        replies: Vec::new(),
    }
}
