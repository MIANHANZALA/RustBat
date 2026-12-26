//! Unicode document search and fuzzy command palette matching.

pub mod command;
pub mod error;
pub mod index;
pub mod query;

pub use command::{CommandItem, fuzzy_match, rank_commands};
pub use error::{Result, SearchError};
pub use index::DocumentSearchIndex;
pub use query::{PageSearchResult, SearchMatch, SearchOptions};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn searches_plain_case_whole_word_regex_and_unicode() {
        let idx = DocumentSearchIndex::from_pages(vec![
            "RustBat renders PDF pages cleanly. سلام دنیا".into(),
            "Another page with rust and RustBat 2026.".into(),
        ]);
        let cancel = AtomicBool::new(false);

        let r = idx
            .search("rustbat", &SearchOptions::default(), &cancel)
            .unwrap();
        assert_eq!(r.len(), 2);

        let cs = idx
            .search(
                "rustbat",
                &SearchOptions {
                    case_sensitive: true,
                    ..Default::default()
                },
                &cancel,
            )
            .unwrap();
        assert!(cs.is_empty());

        let ww = idx
            .search(
                "rust",
                &SearchOptions {
                    whole_word: true,
                    ..Default::default()
                },
                &cancel,
            )
            .unwrap();
        assert_eq!(ww.len(), 1);
        assert_eq!(ww[0].page_index, 1);

        let rx = idx
            .search(
                r"\d{4}",
                &SearchOptions {
                    use_regex: true,
                    ..Default::default()
                },
                &cancel,
            )
            .unwrap();
        assert_eq!(rx[0].matches[0].match_text, "2026");

        let uni = idx
            .search("سلام", &SearchOptions::default(), &cancel)
            .unwrap();
        assert_eq!(uni.len(), 1);
    }

    #[test]
    fn ranks_command_palette_matches() {
        let items = vec![
            CommandItem {
                id: "open".into(),
                title: "Open file".into(),
                category: "File".into(),
                shortcut: Some("Ctrl+O".into()),
            },
            CommandItem {
                id: "org".into(),
                title: "Organize pages".into(),
                category: "Tool".into(),
                shortcut: None,
            },
        ];
        let ranked = rank_commands("opn", &items);
        assert_eq!(ranked[0].0.id, "open");
    }
}
