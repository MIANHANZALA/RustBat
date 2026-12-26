//! Typed errors for document search and fuzzy command matching.

/// Errors returned by `rustbat-search`.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    /// Compiled regular expression was invalid.
    #[error("Invalid regular expression: {0}")]
    InvalidRegex(String),
    /// Search operation was cancelled.
    #[error("Search cancelled")]
    Cancelled,
}

/// Convenience result alias for search operations.
pub type Result<T> = std::result::Result<T, SearchError>;
