# OCR

RustBat includes a local OCR pipeline in `rustbat-ocr`. It recognizes text from a rendered page and can add the result to a PDF as an invisible text layer, making scanned page text searchable while keeping the scanned appearance.

## Run OCR

1. Open the PDF and navigate to the page to recognize.
2. Open **Scan & OCR** from the tools area.
3. Choose a local detection model and a local recognition model.
4. Select **Run OCR on current page**.
5. Review the page and save the PDF with `Ctrl+S`.

Both model files are required. Model selection is local; if RustBat cannot find or load the selected models, OCR reports that status instead of generating text. The OCR runtime supports cancellation and checks model file integrity when installing models.

OCR is designed for scanned page content. It does not guarantee perfect recognition; scan quality, page orientation, contrast, and the model affect results. OCR runs on the current page through the application UI.

## Models and languages

The exported OCR crate contains an English model artifact catalog entry with published model URLs, expected sizes, SHA-256 checksums, and a CC BY-SA 4.0 license label. The crate also defines a broader language catalog, but the application dialog currently asks the user to select local detection and recognition files directly. Do not assume a language is available just because it appears in that catalog; a working model pair must be installed locally.
