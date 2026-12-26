//! Fuzzy command palette matcher and ranker.

use serde::{Deserialize, Serialize};

/// Entry searchable via the `Ctrl+K` command palette.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommandItem {
    pub id: String,
    pub title: String,
    pub category: String,
    pub shortcut: Option<String>,
}

/// Score a fuzzy subsequence match (higher is better). Returns `None` if not matched.
#[must_use]
pub fn fuzzy_match(query: &str, text: &str) -> Option<i64> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let t = text.to_lowercase();
    let mut score: i64 = 0;
    let mut t_chars = t.char_indices().peekable();
    let mut prev_match_idx: Option<usize> = None;

    for qc in q.chars() {
        let mut found = false;
        for (idx, tc) in t_chars.by_ref() {
            if tc == qc {
                found = true;
                score += 10;
                if prev_match_idx.is_some_and(|p| idx == p + qc.len_utf8()) {
                    score += 8; // consecutive bonus
                }
                if idx == 0 {
                    score += 12; // start-of-string bonus
                }
                prev_match_idx = Some(idx);
                break;
            }
        }
        if !found {
            return None;
        }
    }
    if t.contains(&q) {
        score += 20;
    }
    Some(score - (t.len() as i64 / 8))
}

/// Rank command items matching `query`, highest score first.
#[must_use]
pub fn rank_commands<'a>(query: &str, items: &'a [CommandItem]) -> Vec<(&'a CommandItem, i64)> {
    let mut ranked: Vec<(&CommandItem, i64)> = items
        .iter()
        .filter_map(|item| {
            let best = fuzzy_match(query, &item.title)
                .into_iter()
                .chain(fuzzy_match(query, &item.category).map(|s| s - 5))
                .max();
            best.map(|score| (item, score))
        })
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.title.cmp(&b.0.title)));
    ranked
}
