# Changelog

All notable RustBat changes are recorded here. This project is in prerelease; interfaces and behavior may change before 1.0.0.

## [1.0.0-rc.2] — 2026-12-27

Major PDF editing and usability update for RustBat, the free, open-source Adobe Acrobat alternative for Windows built in Rust.

### Features

- **Acrobat-style in-place PDF text editing** — click any text line or drag across multiple lines to select and edit an entire paragraph directly inside the PDF content stream without white-out patches or ghost text.
- **Installed Windows PC fonts** — browse, search, apply, and embed local Windows TrueType (`.ttf`) fonts directly into PDFs via `fontdb` and `ttf-parser`, alongside all 12 standard PDF Base-14 fonts.
- **Automatic style detection** — selecting text automatically detects and populates its font family (with Serif/Mono/Sans fallback), font size, bold, italic, and color in the Edit inspector.
- **Resizable Edit workspace** — draggable left-edge splitter (`240px`–`560px`, capped at viewport width) with tighter spacing and an auto-wrapping, auto-height Selected Text editor.
- **Full text customization** — font family, size, bold, italic, underline, alignment, color swatches, non-destructive per-line find & replace, and undo/redo.
- **Responsive annotations & safety** — word-wrapping resizable Text Box and Sticky Note editors, `Ctrl+Mouse Wheel` document zoom, compact centered Unsaved Changes dialog on tab/window close, and compact multi-line bottom-right notifications.

### Fixes and hardening

- Fixed `ToUnicode` CMap array parsing (`beginbfrange <start> <end> [...]`) and prevented raw WinAnsi fallback on 2-byte CID fonts so Word-exported PDFs no longer show garbled `+`/`-` glyphs.
- Preserved word spaces across separate `TJ` runs and space-only runs when extracting clickable text lines.
- Fixed `?` replacement bug during WinAnsi encoding by decomposing ligatures and Unicode punctuation cleanly.
- Fixed vertical selection-box drift on A4 pages by measuring actual rendered page aspect ratio instead of assuming a fixed ratio.
- Fixed cursor jumping to the end and Backspace deleting only one character in the Selected Text editor while focused.
- Silenced routine informational toasts so notifications appear only for actionable errors and warnings.
- Updated `replace_page_text_styled` to apply surgical per-line edits rather than rewriting the entire page stream.

## [1.0.0-rc.1] — 2026-12-26

First release candidate of RustBat, an offline-first PDF reader and editor for Windows x64.

### Features

- Open, view, navigate, and search PDF documents, with case-sensitive, whole-word, and regular-expression search options.
- Annotate PDFs and manage annotation history; organize pages and perform common document editing and conversion tasks.
- Work with PDF forms, password protection, and signature inspection. The signature UI can place a visual signature; it does not create a certificate-backed digital signature.
- Run OCR using optional locally installed models and create searchable text layers without sending documents to a service.
- Use batch workflows and a Windows desktop interface with light and dark themes.
- Keep application data on the local Windows machine. RustBat has no telemetry.

### Fixes and hardening

- Added integrity checks and explicit local availability reporting for OCR model files.
- Improved PDF text search and searchable OCR text-layer handling, including word spacing after save and reload.
- Hardened form handling so flattening widgets preserves unrelated text annotations.
- Forbid unsafe Rust across the workspace and enable workspace Clippy warnings.

This release candidate is provided under Apache-2.0. See the repository for the current source and release assets.
