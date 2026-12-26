//! Compatibility and recovery integration coverage using disposable PDFs only.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use lopdf::Object;
use rustbat_core::atomic_file;
use rustbat_pdf::{PdfDocument, create_test_pdf};
use rustbat_render::PdfRenderer;
use rustbat_storage::open;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "rustbat-compat-{label}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create disposable test directory");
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

fn generated_pdf(page_count: usize) -> Vec<u8> {
    let pages: Vec<(String, String)> = (0..page_count)
        .map(|index| {
            (
                format!("Page {index}"),
                format!("Disposable fixture page {index}"),
            )
        })
        .collect();
    let refs: Vec<(&str, &str)> = pages
        .iter()
        .map(|(title, body)| (title.as_str(), body.as_str()))
        .collect();
    create_test_pdf("Compatibility stress fixture", &refs).expect("generate fixture PDF")
}

#[test]
fn opens_extracts_renders_and_closes_generated_documents_at_scale() {
    let temp = TempDir::new("scale");
    let cancel = AtomicBool::new(false);

    for count in [1, 10, 100, 500] {
        let path = temp.path().join(format!("pages-{count}.pdf"));
        std::fs::write(&path, generated_pdf(count)).expect("write generated PDF");
        {
            let document = PdfDocument::open_file(&path, None).expect("open generated PDF");
            assert_eq!(document.page_count(), count);
            let extracted = document.extract_page_text(count - 1).unwrap();
            assert!(extracted.contains(&format!("Disposable fixture page {}", count - 1)));
            let rendered = PdfRenderer::render_page(document.raw_bytes(), 0, 0.25, &cancel)
                .expect("render generated PDF");
            assert!(rendered.width > 0 && rendered.height > 0);
        }
        std::fs::remove_file(path).expect("close and remove generated PDF");
    }
}

#[test]
fn handles_rotations_and_mixed_media_boxes() {
    let temp = TempDir::new("geometry");
    let mut source = lopdf::Document::load_mem(&generated_pdf(3)).unwrap();
    let ids = source.get_pages();
    let boxes = [[0, 0, 612, 792], [0, 0, 900, 600], [0, 0, 420, 420]];
    let rotations = [90_i64, 180, 270];
    for (index, (_, id)) in ids.iter().enumerate() {
        let page = source.get_object_mut(*id).unwrap().as_dict_mut().unwrap();
        page.set(
            "MediaBox",
            Object::Array(boxes[index].iter().map(|v| Object::Integer(*v)).collect()),
        );
        page.set("Rotate", Object::Integer(rotations[index]));
    }
    let mut bytes = Vec::new();
    source.save_to(&mut bytes).unwrap();
    let path = temp.path().join("rotated-mixed.pdf");
    std::fs::write(&path, bytes).unwrap();

    let document = PdfDocument::open_file(&path, None).unwrap();
    let pages = document.pages().unwrap();
    assert_eq!(
        pages
            .iter()
            .map(|page| page.rotation_deg)
            .collect::<Vec<_>>(),
        rotations.map(|rotation| rotation as u16)
    );
    assert_eq!((pages[0].width_pt, pages[0].height_pt), (612.0, 792.0));
    assert_eq!((pages[1].width_pt, pages[1].height_pt), (900.0, 600.0));
    assert_eq!((pages[2].width_pt, pages[2].height_pt), (420.0, 420.0));
}

#[test]
fn normalizes_unicode_and_long_windows_paths_without_losing_path_text() {
    let unicode = Path::new(r"C:\Users\Reader\Documents\Résumé-日本語.pdf");
    let normalized = rustbat_platform::normalize_windows_path(unicode);
    assert!(normalized.to_string_lossy().contains("Résumé-日本語.pdf"));

    let long = PathBuf::from(format!("C:\\{}document.pdf", "nested-folder\\".repeat(28)));
    let normalized = rustbat_platform::normalize_windows_path(&long);
    assert!(normalized.to_string_lossy().ends_with("document.pdf"));
    if cfg!(windows) {
        assert!(normalized.to_string_lossy().starts_with("\\\\?\\"));
    } else {
        assert_eq!(normalized, long);
    }
}

#[test]
fn malformed_and_missing_pdfs_fail_without_panicking() {
    let temp = TempDir::new("invalid");
    let malformed = temp.path().join("malformed.pdf");
    std::fs::write(&malformed, b"%PDF-1.7\nnot a valid PDF object table").unwrap();
    let malformed_result = std::panic::catch_unwind(|| PdfDocument::open_file(&malformed, None));
    assert!(malformed_result.is_ok());
    assert!(malformed_result.unwrap().is_err());

    let missing = temp.path().join("missing.pdf");
    assert!(PdfDocument::open_file(missing, None).is_err());
}

#[test]
fn failed_atomic_validation_preserves_original_bytes_and_cleans_temp_files() {
    let temp = TempDir::new("atomic");
    let destination = temp.path().join("document.pdf");
    let original = b"original disposable bytes";
    std::fs::write(&destination, original).unwrap();
    let result = atomic_file::write_validated(&destination, b"invalid replacement", |_| {
        Err(rustbat_core::Error::InvalidInput("fixture rejected".into()))
    });
    assert!(result.is_err());
    assert_eq!(std::fs::read(&destination).unwrap(), original);
    assert!(!destination.with_file_name("document.pdf.bak").exists());
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn recovery_snapshot_can_be_saved_listed_loaded_restored_and_removed() {
    let temp = TempDir::new("recovery");
    let db_path = temp.path().join("library.redb");
    let original_path = temp.path().join("recovered-document.pdf");
    let bytes = generated_pdf(2);
    let storage = open(&db_path).expect("open disposable storage database");
    let snapshot = storage
        .save_recovery_snapshot("doc-1", &original_path.to_string_lossy(), &bytes)
        .unwrap();

    assert_eq!(snapshot.byte_len, bytes.len() as u64);
    assert_eq!(
        storage.list_recovery_snapshots().unwrap(),
        vec![snapshot.clone()]
    );
    assert_eq!(
        storage.load_recovery_snapshot("doc-1").unwrap(),
        Some(snapshot)
    );

    let restored = storage.load_recovery_snapshot("doc-1").unwrap().unwrap();
    std::fs::write(&original_path, &restored.pdf_bytes).unwrap();
    assert_eq!(std::fs::read(&original_path).unwrap(), bytes);
    assert!(storage.remove_recovery_snapshot("doc-1").unwrap());
    assert!(storage.load_recovery_snapshot("doc-1").unwrap().is_none());
    assert!(storage.list_recovery_snapshots().unwrap().is_empty());
    drop(storage);
}
