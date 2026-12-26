//! Search options and match structures.

use serde::{Deserialize, Serialize};

/// Query parameters for document text search.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub use_regex: bool,
    /// Optional inclusive 0-based page range `(start, end)`.
    pub page_range: Option<(usize, usize)>,
}

/// One matching span inside a page's extracted text.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchMatch {
    pub page_index: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub match_text: String,
    pub snippet: String,
}

/// Matches grouped by page index.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageSearchResult {
    pub page_index: usize,
    pub matches: Vec<SearchMatch>,
}
