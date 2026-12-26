//! Unicode-safe document text search index.

use std::sync::atomic::{AtomicBool, Ordering};

use regex::RegexBuilder;

use crate::error::{Result, SearchError};
use crate::query::{PageSearchResult, SearchMatch, SearchOptions};

/// In-memory per-page text index supporting plain, regex, whole-word, and range search.
#[derive(Clone, Debug, Default)]
pub struct DocumentSearchIndex {
    pages: Vec<String>,
}

impl DocumentSearchIndex {
    /// Build an index from per-page extracted text strings.
    #[must_use]
    pub fn from_pages(pages: Vec<String>) -> Self {
        Self { pages }
    }

    /// Number of indexed pages.
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Execute a query across indexed pages, checking `cancel` between pages.
    pub fn search(
        &self,
        query: &str,
        options: &SearchOptions,
        cancel: &AtomicBool,
    ) -> Result<Vec<PageSearchResult>> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = if options.use_regex {
            if options.whole_word {
                format!(r"\b(?:{query})\b")
            } else {
                query.to_string()
            }
        } else {
            let escaped = regex::escape(query);
            if options.whole_word {
                format!(r"\b{escaped}\b")
            } else {
                escaped
            }
        };

        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!options.case_sensitive)
            .unicode(true)
            .build()
            .map_err(|e| SearchError::InvalidRegex(e.to_string()))?;

        let (start, end) = match options.page_range {
            Some((s, e)) => (s, e.min(self.pages.len().saturating_sub(1))),
            None => (0, self.pages.len().saturating_sub(1)),
        };
        if self.pages.is_empty() || start > end {
            return Ok(Vec::new());
        }

        let mut results = Vec::new();
        for (page_index, text) in self.pages.iter().enumerate().take(end + 1).skip(start) {
            if cancel.load(Ordering::Relaxed) {
                return Err(SearchError::Cancelled);
            }
            let mut matches = Vec::new();
            for m in regex.find_iter(text) {
                let snippet = extract_snippet(text, m.start(), m.end(), 36);
                matches.push(SearchMatch {
                    page_index,
                    byte_start: m.start(),
                    byte_end: m.end(),
                    match_text: m.as_str().to_string(),
                    snippet,
                });
            }
            if !matches.is_empty() {
                results.push(PageSearchResult {
                    page_index,
                    matches,
                });
            }
        }
        Ok(results)
    }
}

fn extract_snippet(text: &str, start: usize, end: usize, radius_chars: usize) -> String {
    let prefix_chars: Vec<(usize, char)> = text[..start].char_indices().collect();
    let snippet_start = if prefix_chars.len() > radius_chars {
        prefix_chars[prefix_chars.len() - radius_chars].0
    } else {
        0
    };
    let mut snippet_end = end;
    for (idx, (_offset, ch)) in text[end..].char_indices().enumerate() {
        if idx >= radius_chars {
            break;
        }
        snippet_end = end + _offset + ch.len_utf8();
    }
    text[snippet_start..snippet_end].replace(['\r', '\n'], " ")
}
