# Features

RustBat v1.0.0-rc.1 is a Windows focused PDF reader and editor. The following capabilities are represented in the exported application and crates:

- Open PDFs in tabs, navigate pages, zoom, and fit a page.
- Create a blank PDF, save, and save a copy under another name.
- Search document text and use a fuzzy command palette.
- Edit and organize PDF pages, including rotation, merging, splitting, and compression actions.
- Export page images and convert PDF content to common document or markup formats, including DOCX, HTML, Markdown, XLSX, PPTX, and SVG.
- Add and manage annotations, and use the Annotate workspace.
- Fill forms and use the Fill & Sign workspace; digital signature creation and verification are available through the signature tools.
- Protect PDFs with user and owner passwords, and redact text. Review redactions carefully before saving.
- Print through Windows printing integration.
- Run local OCR on the current page and add recognized text as an invisible searchable PDF text layer.

## Cargo crates

The workspace crate list and responsibilities are documented in [Architecture](ARCHITECTURE.md). The workspace has no crate-defined Cargo feature flags; this page describes application capabilities, not Cargo feature switches.
