<p align="center">
  <img src="docs/assets/logo.png" alt="RustBat — Free, open-source Adobe Acrobat alternative logo" width="160">
</p>

<p align="center">
  <img src="docs/assets/banner.png" alt="RustBat — Free, open-source Adobe Acrobat alternative for Windows built in Rust" width="100%">
</p>

<h1 align="center">RustBat — Free, Open-Source Adobe Acrobat Alternative in Rust</h1>

<p align="center"><strong>Read. Edit. Organize. Own your PDFs — a fast, free, offline alternative to Adobe Acrobat for Windows.</strong></p>

<p align="center">
  <a href="https://github.com/MIANHANZALA/RustBat/releases/tag/v1.0.0-rc.2"><img src="https://img.shields.io/github/v/release/MIANHANZALA/RustBat?include_prereleases&label=latest%20release" alt="Latest release"></a>
  <a href="https://github.com/MIANHANZALA/RustBat/releases"><img src="https://img.shields.io/github/downloads/MIANHANZALA/RustBat/total?label=downloads" alt="Total downloads"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/MIANHANZALA/RustBat" alt="Apache-2.0 license"></a>
  <a href="https://github.com/MIANHANZALA/RustBat/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/MIANHANZALA/RustBat/ci.yml?label=CI" alt="CI build status"></a>
  <img src="https://img.shields.io/badge/Rust-1.92%2B-orange.svg" alt="Rust 1.92 or newer">
  <img src="https://img.shields.io/badge/platform-Windows%20x64-0078D6.svg" alt="Windows x64">
  <a href="https://github.com/MIANHANZALA/RustBat/stargazers"><img src="https://img.shields.io/github/stars/MIANHANZALA/RustBat?style=social" alt="GitHub stars"></a>
</p>

<p align="center">
  <a href="https://github.com/MIANHANZALA/RustBat/releases/tag/v1.0.0-rc.2"><strong>⬇ Download RustBat v1.0.0-rc.2 (Free Windows Installer &amp; Portable)</strong></a>
</p>

<p align="center">
  <img src="docs/screenshots/home-dark.png" alt="RustBat free open-source PDF editor home screen in dark mode" width="100%">
</p>

## Overview

**RustBat** is a **free, open-source Adobe Acrobat alternative for Windows**, built from the ground up in **Rust**. Designed as a lightweight, fast, privacy-first **PDF reader and editor**, RustBat gives you everyday PDF editing, annotation, page organization, form handling, signing, redaction, conversion, and optional local OCR without subscriptions, cloud uploads, watermarks, or telemetry.

If you are looking for an **alternative to Adobe Acrobat**, a **free Acrobat** desktop app, or a **modern open-source PDF editor for Windows 10/11**, RustBat keeps your documents 100% local and runs natively with GPU acceleration (plus a software rendering fallback).

## Why Choose RustBat Over Adobe Acrobat?

For everyday PDF reading, editing, annotating, merging, splitting, and converting, many users find RustBat faster and simpler than Adobe Acrobat — with zero recurring fees or background bloat.

| Feature | RustBat | Adobe Acrobat |
|---|---|---|
| **Price** | **Free forever** (open-source Apache-2.0) | Paid monthly/annual subscription for editing |
| **Account & Sign-in** | **None required** | Account required for most workflows |
| **Privacy & Telemetry** | **100% offline, zero telemetry** | Cloud services and background telemetry |
| **Architecture** | **Native Rust** (lightweight, fast startup) | Heavy desktop suite with background updaters |
| **PDF Text Editing** | **In-place click-to-edit & drag-to-select paragraphs** | Full layout engine (paid Pro tier) |
| **Installed PC Fonts** | **Use & embed local Windows `.ttf` fonts** | Supported (paid tier) |
| **Watermarks** | **None** | None (paid tier) |
| **Portable Mode** | **Yes (`RustBat-Portable.zip`)** | No |
| **Source Code** | **Open source on GitHub** | Proprietary |

*Note: Adobe Acrobat Pro remains stronger for certain niche prepress and enterprise workflows; see [Known limitations](#known-limitations) for RustBat's current scope.*

## Key Features

- **Acrobat-style PDF text editing** — click any text line or drag across a paragraph to edit it directly in place, with automatic detection of font family, size, bold, italic, and color, and surgical content-stream updates that keep the rest of the page intact.
- **Installed Windows PC fonts** — browse, search, apply, and embed local Windows TrueType (`.ttf`) fonts directly into your PDFs alongside all 12 standard PDF Base-14 fonts.
- **Fast native PDF reader** — open, browse, zoom smoothly with `Ctrl+Mouse Wheel`, search text (case-sensitive, whole-word, regex), and navigate with keyboard shortcuts.
- **Annotations & markup** — highlight, sticky notes, resizable word-wrapping text boxes, drawing tools, and eraser with undo/redo.
- **Page organization** — merge, split, reorder, rotate, and compress PDF files offline.
- **Resizable Edit workspace** — drag the Edit inspector splitter to adjust width comfortably, with error-only notifications that stay out of your way.
- **Unsaved changes protection** — prompts to save, discard, or cancel before closing a modified tab or window.
- **PDF conversion** — export PDFs to DOCX, XLSX, PPTX, HTML, Markdown, PNG, and SVG locally.
- **Forms, security & redaction** — work with PDF forms, permissions, redaction risk inspection, and verified text redaction for supported content.
- **Windows printing** — print directly through native Windows printer support.
- **Optional offline OCR** — run local OCR with separately supplied model weights so scanned PDFs never leave your PC.

Feature availability and fidelity depend on the PDF's structure; see [Known limitations](#known-limitations).

## Screenshots

| Home · Light | Home · Dark |
|:---:|:---:|
| ![RustBat home in light mode](docs/screenshots/home-light.png) | ![RustBat home in dark mode](docs/screenshots/home-dark.png) |

| Workspace | Editor | Annotations |
|:---:|:---:|
| ![RustBat workspace](docs/screenshots/workspace.png) | ![RustBat editor](docs/screenshots/editor.png) | ![RustBat annotations](docs/screenshots/annotations.png) |

| Organize | Tools | Sign |
|:---:|:---:|
| ![RustBat organize](docs/screenshots/organize.png) | ![RustBat tools](docs/screenshots/tools.png) | ![RustBat signing](docs/screenshots/sign.png) |

| Settings |  |  |
|:---:|:---:|:---:|
| ![RustBat settings](docs/screenshots/settings.png) |  |  |

## Installation

Download the free Windows installer, `RustBat-Setup.exe`, from the [v1.0.0-rc.2 release](https://github.com/MIANHANZALA/RustBat/releases/tag/v1.0.0-rc.2) and run it. See [INSTALLATION.md](INSTALLATION.md) for setup details and troubleshooting.

## Portable Version

Download `RustBat-Portable.zip` from the same [v1.0.0-rc.2 release page](https://github.com/MIANHANZALA/RustBat/releases/tag/v1.0.0-rc.2), extract it to a writable folder, and launch `RustBat.exe` (no installation or console window required). Keep the extracted folder together so the app can access its bundled files.

## Supported PDF Functionality

| Area | Support |
|---|---|
| **Reading** | Open and view PDF documents, navigate pages, `Ctrl+Mouse Wheel` zoom, and search text (case-sensitive, whole-word, regex). |
| **In-Place Text Editing** | Click-to-edit single lines or drag-to-select multi-line paragraphs, auto-detect font/size/style/color, reflow within the original column, and embed installed Windows `.ttf` fonts. |
| **Annotations** | Sticky notes, resizable word-wrapping text boxes, drawing, highlighting, eraser, and undo/redo history. |
| **Page Organization** | Reorder, rotate, extract, merge, split, and losslessly compress eligible streams. |
| **Forms** | PDF form filling and flattening support. |
| **Signing** | Visual PDF signature placement and signature inspection. |
| **Security & Redaction** | Permission handling, security inspection, and verified text redaction for supported content. Some complex structures are refused safely. |
| **Conversion** | Text-oriented exports to DOCX, XLSX, PPTX, HTML, and Markdown; raster PNG and vector SVG export. |
| **Printing** | Native Windows printer support. |
| **OCR** | Optional 100% local offline OCR with separately supplied model weights. |

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+O` | Open a PDF |
| `Ctrl+N` | Create a new document |
| `Ctrl+S` | Save |
| `Ctrl+Shift+S` | Save as |
| `Ctrl+P` | Print |
| `Ctrl+F` | Find in document |
| `Ctrl+K` | Open quick actions |
| `Ctrl+Z` | Undo |
| `Ctrl+Y` | Redo |
| `Ctrl+W` | Close document |
| `Ctrl+=` / `Ctrl+-` | Zoom in / out |
| `Ctrl+0` | Reset zoom |
| `Ctrl+Mouse Wheel` | Zoom document in / out |
| `Arrow` / `PageUp` / `PageDown` | Move through the document |
| `Escape` | Close the active dialog or cancel the current action |

## Frequently Asked Questions (Adobe Acrobat Alternative)

### Is RustBat a free alternative to Adobe Acrobat?
Yes. RustBat is a **100% free, open-source alternative to Adobe Acrobat** licensed under Apache-2.0. There are no subscriptions, no trial expirations, no mandatory accounts, and no watermarks.

### How does RustBat compare to Adobe Acrobat — is it better for everyday use?
If you want a **fast, lightweight, offline PDF editor for Windows** without subscriptions, telemetry, or heavy background processes, RustBat is designed specifically for that. For specialized enterprise prepress or proprietary Adobe cloud workflows, Adobe Acrobat Pro still offers features RustBat does not aim to replace.

### Is RustBat written in Rust?
Yes. RustBat is an **Acrobat alternative written in Rust** (17-crate Cargo workspace) using the **Iced** native GUI toolkit and **lopdf**, forbidding `unsafe` Rust across the workspace.

### Can I edit PDF text for free without watermarks?
Yes. RustBat supports **in-place PDF text editing** — click a line or drag to select an entire paragraph, change its text, font (including installed Windows `.ttf` fonts), size, bold, italic, underline, alignment, or color, and save with zero watermarks.

### Does RustBat work offline?
Yes. RustBat is an **offline PDF reader and editor**. All reading, editing, annotation, merging, splitting, compression, redaction, conversion, and optional OCR (once models are downloaded) run locally on your Windows PC.

### Does RustBat run on Windows 10 and Windows 11?
Yes. Both the installer (`RustBat-Setup.exe`) and portable build (`RustBat-Portable.zip`) target Windows 10 and Windows 11 (64-bit x64).

## System Requirements

- Windows 10 or Windows 11, 64-bit (x64).
- A modern x64 processor and memory proportional to the PDFs you open.
- GPU-accelerated rendering with automatic software rendering fallback.
- Internet access is only needed to download RustBat or optional OCR models; routine PDF work is completely offline.

## Privacy and Offline Processing

RustBat is built for local-first processing: documents stay on your device during normal use, and application data is stored in a local database. RustBat has **zero telemetry**. Optional OCR runs locally after model weights are imported. Read the [Privacy Policy](PRIVACY.md) for details.

## Technology Stack

- **Rust 2024** (MSRV **1.92**), with `unsafe_code = "forbid"` across the workspace.
- **Iced 0.14** for the native GUI (`wgpu` and `tiny-skia` backends).
- **lopdf** for PDF parsing, editing, and serialization.
- **fontdb** & **ttf-parser** for local Windows `.ttf` font discovery and PDF font embedding.
- Windows printing and cryptography via Win32 APIs (CryptoAPI).
- Optional local OCR via **ocrs** and **RTen**.
- **Inno Setup** for the Windows installer.

## Building from Source

See [BUILDING.md](BUILDING.md) for prerequisites, build commands, and packaging instructions.

## Project Architecture

RustBat is organized as a 17-crate Rust workspace separating the app entry point, core utilities, local storage, design system, UI, PDF model and rendering, editing, annotations, forms, signatures, conversion, OCR, search, security, Windows platform integration, and batch operations. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for details.

## Roadmap

See [ROADMAP.md](ROADMAP.md) for planned work and project direction.

## Known Limitations

- `v1.0.0-rc.2` is a prerelease; workflows and compatibility may still evolve before `v1.0.0`.
- Release executables are not code-signed yet, so Windows SmartScreen may show an unknown publisher warning.
- OCR is optional and requires model weights to be imported locally.
- Redaction safely refuses some composite Type0/CID font content that cannot be inspected with confidence.
- Conversion exports focus on document text and may not preserve complex original page layouts, fonts, or embedded objects.

## Contributing

Bug reports, documentation improvements, and code contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) and follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Security Reporting

Please report vulnerabilities privately using the process in [SECURITY.md](SECURITY.md). Avoid filing a public issue with exploit details before the maintainers have responded.

## License

RustBat is licensed under the [Apache License 2.0](LICENSE). Third-party component licenses and notices are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Acknowledgements

RustBat is built with the Rust ecosystem and open-source libraries, including Iced, lopdf, fontdb, and ttf-parser, and benefits from the work of their maintainers and contributors.

## Give RustBat a Star

If you find RustBat helpful as a **free, open-source alternative to Adobe Acrobat**, consider [starring the repository on GitHub](https://github.com/MIANHANZALA/RustBat). Stars help others discover the project and support continued development.
