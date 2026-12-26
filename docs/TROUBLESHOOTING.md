# Troubleshooting

## A PDF will not open or render

Confirm that the file is a readable PDF and try opening it again. If the document is damaged or uses PDF content that the renderer cannot handle, RustBat may report an open or render error. Try another PDF to determine whether the issue is specific to one file.

## Changes are missing after closing

Save edits with `Ctrl+S`. OCR and other document operations can update the current document without writing the result to disk immediately. Check the status message and save before closing the tab.

## OCR reports that a model is missing or invalid

RustBat OCR requires both a detection model and a recognition model. Open **Scan & OCR**, select each local model file, and run OCR again. Model files must be valid RTEN model files; an absent or invalid file prevents OCR initialization. OCR is local and works with installed model files.

## OCR finds no text or produces poor results

Check that the scanned page is legible, upright, and has adequate contrast. Recognition quality depends on the scan and the installed models. The current UI operation applies OCR to the current page; navigate to the page you want before running it.

## Printing is unavailable

Check that a Windows printer is installed and available to the system. Open print options with `Ctrl+P`, then select an available printer. Printer availability is supplied by Windows integration.

## A redaction needs review

Review the resulting page before saving. Redaction status may call out image content or composite fonts that cannot be fully inspected as text. Confirm visually that sensitive material is no longer visible.
