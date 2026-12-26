# Installation

RustBat v1.0.0-rc.1 is a prerelease for Windows x64.

## Recommended: installer

1. Open the [RustBat repository](https://github.com/MIANHANZALA/RustBat) and choose the v1.0.0-rc.1 release.
2. Download `RustBat-Setup.exe` and run it. The installer is per-user and does not require administrator privileges.
3. Launch RustBat from the Start menu or the optional desktop shortcut.

## Portable ZIP

Download `RustBat-Portable.zip` from the same release, extract it to a folder you can write to, and run `RustBat.exe`. Keep the extracted folder together when moving the portable copy.

## Verify the download

Download `SHA256SUMS.txt` from the release alongside the installer or ZIP. In PowerShell, run `Get-FileHash` for the downloaded file and compare its SHA256 value with the matching entry in `SHA256SUMS.txt`:

```powershell
Get-FileHash .\RustBat-Setup.exe -Algorithm SHA256
Get-FileHash .\RustBat-Portable.zip -Algorithm SHA256
```

Only verify the file you downloaded. If the computed hash does not match the corresponding entry, delete that download and obtain it again from the release page.

## OCR models

OCR models are optional. If you install them, RustBat stores and runs them locally. Model downloads are separate from the installer and may require an internet connection; the document being processed is not uploaded.
