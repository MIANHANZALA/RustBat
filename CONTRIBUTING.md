# Contributing

Thanks for helping improve RustBat. Bug reports, focused fixes, documentation improvements, and feature proposals are welcome.

## Before opening a change

1. Search existing issues and discussions in the [RustBat repository](https://github.com/MIANHANZALA/RustBat) to avoid duplicate work.
2. For a substantial change, open an issue first with the problem, the expected behavior, and any compatibility concerns.
3. Keep pull requests focused. Explain the user-visible effect, implementation choices, and any known limitations.

## Development checks

Use Windows x64 with Rust 1.92 or newer. Before submitting, run the checks listed in [BUILDING.md](BUILDING.md): formatting, Clippy, tests, and a locked release build. Include steps to reproduce any bug fix and screenshots for visible UI changes when useful.

Do not include private documents, secrets, credentials, or machine-specific paths in source, logs, screenshots, or reports. Avoid adding network behavior or telemetry; RustBat is designed to be offline-first. Optional OCR model files should remain local and must retain clear licensing and integrity information.

## Pull request review

Please describe:

- What changed and why.
- How the change was checked.
- Any user-facing behavior, data format, or security implications.

By submitting a contribution, you agree that it is offered under the project’s Apache-2.0 license. Contributions must follow the [Code of Conduct](CODE_OF_CONDUCT.md). For security vulnerabilities, use the private reporting route in [SECURITY.md](SECURITY.md) instead of a public issue.
