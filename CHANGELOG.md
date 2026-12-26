# Changelog

All notable RustBat changes are recorded here. This project is in prerelease; interfaces and behavior may change before 1.0.0.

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
