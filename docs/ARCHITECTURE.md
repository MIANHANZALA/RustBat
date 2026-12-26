# Architecture

RustBat is a Windows focused PDF reader and editor built as a Rust workspace. The application binary is `rustbat`, in the `rustbat-app` crate. The workspace uses Rust edition 2024 and has a minimum Rust version of 1.92.

## Workspace crates

| Crate | Responsibility |
| --- | --- |
| `rustbat-app` | Application entry point, window lifecycle, keyboard handling, coordinating UI actions with document services. |
| `rustbat-ui` | Iced interface, workspaces, dialogs, document controls, and canvas annotation interaction. |
| `rustbat-design` | Shared visual design definitions used by the UI. |
| `rustbat-core` | Shared configuration, paths, errors, progress, logging, panic handling, and atomic file support. |
| `rustbat-storage` | Persistent application data storage. |
| `rustbat-pdf` | PDF document model and document operations. |
| `rustbat-render` | PDF page rendering, render engine integration, and caching. |
| `rustbat-editor` | PDF editing operations. |
| `rustbat-annotations` | Annotation data and annotation storage. |
| `rustbat-forms` | PDF form operations and form data handling. |
| `rustbat-signatures` | PDF digital signature support and signature verification. |
| `rustbat-convert` | PDF conversion and export operations. |
| `rustbat-ocr` | Local OCR model management, image recognition, and searchable text-layer creation. |
| `rustbat-search` | Document text search and fuzzy command-palette matching. |
| `rustbat-security` | PDF security and protection operations. |
| `rustbat-platform` | Platform integration, including Windows printing and certificate support. |
| `rustbat-batch` | Batch operation support. |

The application composes these libraries. UI actions are represented as messages in `rustbat-ui`; `rustbat-app` handles application level work such as file selection, rendering coordination, printing, OCR execution, and persistence.

## Build configuration

The workspace uses Cargo resolver 2. No workspace crate declares Cargo features in its manifest. The `iced` dependencies do enable their own dependency features for the required rendering, image, SVG, canvas, and async support; these are dependency configuration, not RustBat feature flags.

The release profile enables thin LTO, one codegen unit, and symbol stripping. Rust unsafe code is forbidden workspace-wide, with a platform-specific allowance in `rustbat-platform` for Windows integration.
