//! PDF document parsing, metadata inspection, outline reading, and text extraction.

pub mod document;
pub mod error;
pub mod model;

pub use document::{PdfDocument, create_test_pdf};
pub use error::{PdfError, Result};
pub use model::{AttachmentInfo, DocumentSummary, OutlineItem, PageInfo, PdfMetadata};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_generated_pdf_metadata_pages_and_text() {
        let bytes = create_test_pdf(
            "Sample Report",
            &[
                ("Chapter One", "Hello from RustBat page one."),
                ("Chapter Two", "Second page text content."),
            ],
        )
        .unwrap();
        let doc = PdfDocument::from_bytes(bytes, None).unwrap();
        let meta = doc.metadata();
        assert_eq!(meta.title.as_deref(), Some("Sample Report"));
        assert_eq!(meta.page_count, 2);
        assert!(!meta.encrypted);

        let p0 = doc.page_info(0).unwrap();
        assert!((p0.width_pt - 612.0).abs() < 0.1);
        assert!((p0.height_pt - 792.0).abs() < 0.1);
        assert_eq!(p0.rotation_deg, 0);

        let text = doc.extract_page_text(0).unwrap();
        assert!(text.contains("Chapter One"));
        assert!(matches!(
            doc.page_info(99),
            Err(PdfError::PageOutOfRange {
                index: 99,
                count: 2
            })
        ));
    }
}
