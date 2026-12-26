//! Typed errors for PDF page and thumbnail rasterization.

/// Errors returned by `rustbat-render`.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// Failed to parse or interpret PDF bytes.
    #[error("PDF render error: {0}")]
    Pdf(String),
    /// Rendering was cancelled before completion.
    #[error("Render operation cancelled")]
    Cancelled,
    /// Requested page index does not exist.
    #[error("Page index {index} out of range (document has {count} pages)")]
    InvalidPage { index: usize, count: usize },
    /// Requested output dimensions exceed safety limit.
    #[error("Requested render dimensions {width}x{height} exceed safety limit {max}")]
    ResourceLimit { width: u32, height: u32, max: u32 },
}

/// Convenience result alias for rendering operations.
pub type Result<T> = std::result::Result<T, RenderError>;
