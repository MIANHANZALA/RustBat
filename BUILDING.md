# Building RustBat

## Requirements

- Windows x64.
- Rust 1.92 or newer, with the MSVC toolchain and the Windows target available.
- Inno Setup 6 to build the Windows installer.

## Build and check

Run these commands from the repository root in PowerShell or a Rust-enabled terminal:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release -p rustbat-app --locked
```

The release executable is produced under `target\release` as `rustbat.exe`. The Inno Setup script expects the staged executable as `dist\RustBat.exe`.

## Build the installer

Install Inno Setup 6, build the release executable, then compile `installer\RustBat.iss` with the Inno Setup compiler. The script expects the executable at `dist\RustBat.exe` and writes the installer into `dist`. Check the installer script and release workflow for the exact staging steps used to assemble distributable assets.

## Notes

The Cargo lockfile is committed; keep `--locked` on release and verification commands. Optional OCR model files are not required to compile RustBat and are managed separately from the application build.
