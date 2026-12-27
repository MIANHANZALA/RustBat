# Third-Party Notices

RustBat is distributed under the Apache License, Version 2.0. The workspace declares `Apache-2.0` for its RustBat crates; see [`LICENSE`](LICENSE). The checked-in `LICENSE` file identifies Apache 2.0 and includes its grant and disclaimer, but is a shortened notice rather than the complete standard Apache 2.0 text. The canonical license text is available at <https://www.apache.org/licenses/LICENSE-2.0>.

## Rust dependencies

RustBat is a Cargo workspace with 17 first-party crates. Third-party package versions and registry sources are recorded in `Cargo.lock`; dependency versions below are those selected by that lockfile for direct dependencies declared in the workspace crates. License identifiers are from the locally available upstream crate `Cargo.toml` metadata where checked. `MIT OR Apache-2.0` and `Apache-2.0 OR MIT` mean the upstream offers a choice of those licenses. For packages whose metadata was not available for verification here, consult the linked upstream crate repository and its included license files before redistributing.

| Crate(s) | Locked version | License |
| --- | ---: | --- |
| `iced` | 0.14.0 | MIT |
| `lopdf` | 0.48.0 | MIT |
| `hayro` | 0.10.0 | Apache-2.0 OR MIT |
| `ocrs` | 0.10.4 | MIT OR Apache-2.0 |
| `rten`, `rten-imageproc` | 0.21.0 | MIT OR Apache-2.0 |
| `windows` | 0.58.0 | MIT OR Apache-2.0 |
| `rfd` | 0.18.0 | MIT |
| `png` | 0.18.1 | MIT OR Apache-2.0 |
| `serde` | 1.0.230 | MIT OR Apache-2.0 |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 |
| `thiserror` | 2.0.24 | MIT OR Apache-2.0 |
| `rayon` | 1.12.0 | MIT OR Apache-2.0 |
| `redb` | 5.0.1 | MIT OR Apache-2.0 |
| `toml` | 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 |
| `tracing`, `tracing-subscriber` | 0.1.45, 0.3.24 | MIT |
| `lru` | 0.19.2 | MIT |
| `regex` | 1.13.2 | MIT OR Apache-2.0 |
| `cms` | 0.2.3 | Apache-2.0 OR MIT |
| `const-oid` | 0.9.6 | Apache-2.0 OR MIT |
| `der` | 0.7.10 | Apache-2.0 OR MIT |
| `p256` | 0.13.2 | Apache-2.0 OR MIT |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 |
| `spki` | 0.7.3 | Apache-2.0 OR MIT |
| `x509-cert` | 0.2.5 | Apache-2.0 OR MIT |
| `rcgen` (development/test dependency) | 0.13.2 | MIT OR Apache-2.0 |
| `winresource` (build dependency) | 0.1.34 | MIT |
| `fontdb` | 0.23.0 | MIT OR Apache-2.0 |
| `ttf-parser` | 0.25.1 | MIT OR Apache-2.0 |

The lockfile also includes transitive crates; their individual notices and license texts remain with the corresponding upstream packages. The Cargo registry packages in the lockfile use the crates.io registry source. Review the package metadata and licenses in the exact source distributions when producing a complete binary distribution notice bundle.

## Bundled assets

The artwork in `assets/branding/` (RustBat Infinity SVG, PNG, and ICO variants) is RustBat project artwork and is covered by the project Apache-2.0 license unless a file states otherwise. No font files were found in `assets/fonts/` (the directory is absent or empty); no separate font notice is currently required. SVG parity fixtures in `assets/parity-fixtures/` are included in the repository as project assets and are likewise covered by Apache-2.0 unless a fixture carries a separate attribution.

## Optional OCR model weights

OCR model weights are downloaded separately by users and are not bundled with this source tree. Any such weights are subject to the model publisher's license and terms, which may differ from RustBat's license. Users should review those terms before downloading or redistributing model files.

