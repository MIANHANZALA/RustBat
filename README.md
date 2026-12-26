<p align="center">
  <img src="docs/assets/logo.png" alt="RustBat logo" width="160">
</p>

<p align="center">
  <img src="docs/assets/banner.png" alt="RustBat — a modern PDF workspace for Windows" width="100%">
</p>

<h1 align="center">RustBat</h1>

<p align="center"><strong>Read. Edit. Organize. Own your PDFs.</strong></p>

<p align="center">
  <a href="https://github.com/MIANHANZALA/RustBat/releases/tag/v1.0.0-rc.1"><img src="https://img.shields.io/github/v/release/MIANHANZALA/RustBat?include_prereleases&label=latest%20release" alt="Latest release"></a>
  <a href="https://github.com/MIANHANZALA/RustBat/releases"><img src="https://img.shields.io/github/downloads/MIANHANZALA/RustBat/total?label=downloads" alt="Total downloads"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/MIANHANZALA/RustBat" alt="Apache-2.0 license"></a>
  <a href="https://github.com/MIANHANZALA/RustBat/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/MIANHANZALA/RustBat/ci.yml?label=CI" alt="CI build status"></a>
  <img src="https://img.shields.io/badge/Rust-1.92%2B-orange.svg" alt="Rust 1.92 or newer">
  <img src="https://img.shields.io/badge/platform-Windows%20x64-0078D6.svg" alt="Windows x64">
  <a href="https://github.com/MIANHANZALA/RustBat/stargazers"><img src="https://img.shields.io/github/stars/MIANHANZALA/RustBat?style=social" alt="GitHub stars"></a>
</p>

<p align="center">
  <a href="https://github.com/MIANHANZALA/RustBat/releases/tag/v1.0.0-rc.1"><strong>⬇ Download RustBat v1.0.0-rc.1</strong></a>
</p>

<p align="center">
  <img src="docs/screenshots/home-dark.png" alt="RustBat home screen in dark mode" width="100%">
</p>

## Overview

RustBat is a fast, open-source PDF reader and editor for Windows, built with Rust and designed around privacy, performance and a modern desktop experience.

## Key features

- Browse and render PDF documents in a native desktop workspace.
- Search document text and navigate pages with keyboard controls.
- Edit PDFs with page organization, annotations, and form support.
- Merge, split, and compress PDF files.
- Export document content to DOCX, XLSX, PPTX, HTML, Markdown, PNG, and SVG.
- Print through Windows printing support.
- Apply PDF permissions, inspect redaction risks, and redact supported text content.
- Use optional local OCR when model weights are provided.

Feature availability and fidelity depend on the PDF's structure; see [Known limitations](#known-limitations).

## Screenshots

| Home · Light | Home · Dark |
|:---:|:---:|
| ![RustBat home in light mode](docs/screenshots/home-light.png) | ![RustBat home in dark mode](docs/screenshots/home-dark.png) |

| Workspace | Editor | Annotations |
|:---:|:---:|:---:|
| ![RustBat workspace](docs/screenshots/workspace.png) | ![RustBat editor](docs/screenshots/editor.png) | ![RustBat annotations](docs/screenshots/annotations.png) |

| Organize | Tools | Sign |
|:---:|:---:|:---:|
| ![RustBat organize](docs/screenshots/organize.png) | ![RustBat tools](docs/screenshots/tools.png) | ![RustBat signing](docs/screenshots/sign.png) |

| Settings |  |  |
|:---:|:---:|:---:|
| ![RustBat settings](docs/screenshots/settings.png) |  |  |

## Installation

Download the release installer, `RustBat-Setup.exe`, from the [v1.0.0-rc.1 release](https://github.com/MIANHANZALA/RustBat/releases/tag/v1.0.0-rc.1) and run it. See [INSTALLATION.md](INSTALLATION.md) for setup details and troubleshooting.

## Portable version

Download `RustBat-Portable.zip` from the same [release page](https://github.com/MIANHANZALA/RustBat/releases/tag/v1.0.0-rc.1), extract it to a folder you can write to, and launch the included RustBat executable. Keep the extracted folder together so the app can access its bundled files.

## Supported PDF functionality

| Area | Support |
|---|---|
| Reading | Open and view PDF documents, navigate pages, and search text. |
| Editing | PDF editing and page organization tools are included; complex source layouts may limit fidelity. |
| Annotations | Annotation workflows are available. |
| Forms | PDF form handling is included. |
| Signing | PDF signing support is included; signature validity depends on the certificate and viewer. |
| Security / redaction | Permission handling, security inspection, and verified text redaction for supported content. Some structures are refused safely. |
| Merge / split / compress | Merge PDFs, extract page ranges, and losslessly compress eligible streams. |
| Conversion | Text-oriented exports to DOCX, XLSX, PPTX, HTML, and Markdown; raster PNG and vector SVG export. These exports do not promise full layout or object fidelity. |
| Printing | Windows printer support. |
| OCR | Optional local OCR with separately supplied model weights. |

## Keyboard shortcuts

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
| `Ctrl+Mouse Wheel` | Change zoom |
| `Arrow` / `PageUp` / `PageDown` | Move through the document |
| `Escape` | Close the active dialog or cancel the current action |

## System requirements

- Windows 10 or Windows 11, 64-bit.
- A modern x64 processor and enough memory for the PDFs you work with.
- A graphics-capable system for GPU rendering. RustBat also includes a software rendering fallback for systems where GPU rendering is unavailable or unsuitable.
- Internet access is only needed to download RustBat or optional OCR models; routine PDF work is local.

## Privacy and offline processing

RustBat is designed for local processing: documents stay on your device during normal use, and application data uses a local SQLite database. RustBat has zero telemetry. Optional OCR runs locally after model weights are imported. Read the [Privacy Policy](PRIVACY.md) for details.

## Technology stack

- **Rust 2024** with a minimum supported Rust version of **1.92**.
- **Iced 0.14** for the native interface, using `wgpu` and `tiny-skia` rendering backends.
- **lopdf** for PDF document operations.
- Windows printing and cryptography through Win32 APIs, including CryptoAPI.
- Optional local OCR with **ocrs** and **RTen**.
- **Inno Setup** for the Windows installer.

## Building from source

See [BUILDING.md](BUILDING.md) for prerequisites, build commands, and packaging instructions.

## Project architecture

RustBat is organized as a 17-crate Rust workspace. The crates separate the app entry point, core utilities, local storage, design system, UI, PDF model and rendering, editing, annotations, forms, signatures, conversion, OCR, search, security, Windows platform integration, and batch operations. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the architecture overview.

## Roadmap

See [ROADMAP.md](ROADMAP.md) for planned work and project direction.

## Known limitations

- `v1.0.0-rc.1` is a prerelease; workflows and compatibility may still change.
- Release executables are not code-signed yet, so Windows may show a publisher warning.
- OCR is optional and requires model weights to be imported locally.
- Redaction safely refuses some composite Type0/CID font content that cannot be inspected with confidence.
- Conversion exports focus on document text and may not preserve the original page layout, fonts, or embedded objects.

## Contributing

Bug reports, documentation improvements, and code contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) and follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Security reporting

Please report vulnerabilities privately using the process in [SECURITY.md](SECURITY.md). Avoid filing an issue with exploit details before the maintainers have had a chance to respond.

## License

RustBat is licensed under the [Apache License 2.0](LICENSE). Third-party component licenses and notices are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Acknowledgements

RustBat is built with the Rust ecosystem and open-source libraries, including Iced and lopdf, and benefits from the work of their maintainers and contributors. Thanks to everyone who tests, reports issues, improves documentation, and contributes code.

## Give RustBat a star

If RustBat is useful to you, consider [starring the project on GitHub](https://github.com/MIANHANZALA/RustBat). Stars help others discover the project and encourage its continued development.
