# FAQ

## What is RustBat?

RustBat is an open-source PDF reader and editor for Windows. This documentation describes version v1.0.0-rc.1.

## Which operating system does it target?

The application is Windows focused and includes Windows printing and certificate integration.

## Does RustBat have Cargo feature flags?

The workspace crates do not declare crate-level Cargo features. See [Architecture](ARCHITECTURE.md) for the workspace crates and [Features](FEATURES.md) for application capabilities.

## Does OCR require an internet connection?

OCR inference uses local model files. The application expects you to select local detection and recognition models; model files need to be obtained separately if they are not already present.

## Does OCR work on every page automatically?

The current application OCR dialog runs on the current page. Navigate to each page you want to recognize and run OCR there.

## How do I save or print?

Use `Ctrl+S` to save and `Ctrl+P` to open print options. See [Keyboard Shortcuts](KEYBOARD_SHORTCUTS.md) for the full shortcut list.

## How do I report an issue?

Use the [RustBat GitHub repository](https://github.com/MIANHANZALA/RustBat) to report an issue or review the project.
