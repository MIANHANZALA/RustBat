//! Typed errors for PDF parsing, metadata inspection, and text extraction.

use std::path::PathBuf;

/// Errors returned by `rustbat-pdf` operations.
#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    /// Failed to read or write a file on disk.
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// PDF parsing or structural validation failed.
    #[error("PDF parse error: {0}")]
    Parse(String),
    /// The document requires a password to open.
    #[error("PDF document is encrypted and requires a password")]
    Encrypted,
    /// The supplied password did not decrypt the document.
    #[error("Invalid PDF password")]
    InvalidPassword,
    /// Requested page index is outside the document's page count.
    #[error("Page index {index} out of range (document has {count} pages)")]
    PageOutOfRange { index: usize, count: usize },
    /// Failed to write or save PDF output.
    #[error("PDF write error: {0}")]
    Write(String),
    /// Feature or encoding is not supported by this build.
    #[error("Unsupported PDF feature: {0}")]
    Unsupported(String),
}

/// Convenience result alias for PDF operations.
pub type Result<T> = std::result::Result<T, PdfError>;
