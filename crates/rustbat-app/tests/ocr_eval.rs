//! Real offline printed-English OCR evaluation and render diagnostics.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use rustbat_render::PdfRenderer;

const HELVETICA_TEXT: &str = "Invoice 1042\nRustBat supplies clear printed documents for reliable search.\nDescription Quantity Unit Price Total\nPaper 2 4.50 9.00\nFolders 3 2.00 6.00\nTotal 15.00";
const KRILLA_TITLE: &str = "RustBat OCR Fixture";
const KRILLA_HEADING: &str = "Fixture";
const KRILLA_BODY: &str = "Clear printed documents for reliable search.";
const PARAGRAPH_TEXT: &str = "RustBat keeps documents clear and searchable.\nPrinted pages remain easy to read.\nOffline tools protect private work.";
const INVOICE_TEXT: &str = "Invoice 2048\nItem Quantity Price Total\nPaper 2 4.50 9.00\nFolders 3 2.00 6.00\nGrand Total 15.00";

fn printed_english_pdf() -> Vec<u8> {
    let lines = [
        "Invoice 1042",
        "RustBat supplies clear printed documents for reliable search.",
        "Description Quantity Unit Price Total",
        "Paper 2 4.50 9.00",
        "Folders 3 2.00 6.00",
        "Total 15.00",
    ];
    let mut content = String::from("BT\n/F1 14 Tf\n");
    for (line_index, line) in lines.iter().enumerate() {
        let y = 720 - line_index * 24;
        content.push_str(&format!("1 0 0 1 72 {y} Tm\n({line}) Tj\n"));
    }
    content.push_str("ET\n");
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let content_id = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => Object::Reference(pages_id),
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => Object::Reference(font_id) } },
        "Contents" => Object::Reference(content_id),
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1,
        }),
    );
    let catalog_id =
        doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => Object::Reference(pages_id) });
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes)
        .expect("serialize Helvetica fixture");
    bytes
}

fn simple_lines_pdf(lines: &[&str]) -> Vec<u8> {
    let mut content = String::from("BT\n/F1 14 Tf\n");
    for (i, line) in lines.iter().enumerate() {
        content.push_str(&format!("1 0 0 1 72 {} Tm\n({line}) Tj\n", 720 - i * 28));
    }
    content.push_str("ET\n");
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let content_id = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page_id = doc.add_object(dictionary! {"Type"=>"Page", "Parent"=>Object::Reference(pages_id), "MediaBox"=>vec![0.into(),0.into(),612.into(),792.into()], "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>Object::Reference(font_id)}}, "Contents"=>Object::Reference(content_id)});
    doc.objects.insert(
        pages_id,
        Object::Dictionary(
            dictionary! {"Type"=>"Pages", "Kids"=>vec![Object::Reference(page_id)], "Count"=>1},
        ),
    );
    let catalog_id =
        doc.add_object(dictionary! {"Type"=>"Catalog", "Pages"=>Object::Reference(pages_id)});
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).expect("serialize line fixture");
    bytes
}

fn rotate_90(rgba: &[u8], width: u32, height: u32) -> (Vec<u8>, u32, u32) {
    let (w, h) = (height, width);
    let mut out = vec![255; rgba.len()];
    for y in 0..height {
        for x in 0..width {
            let (nx, ny) = (height - 1 - y, x);
            let a = ((y * width + x) * 4) as usize;
            let b = ((ny * w + nx) * 4) as usize;
            out[b..b + 4].copy_from_slice(&rgba[a..a + 4]);
        }
    }
    (out, w, h)
}

fn rotate_tilted(rgba: &[u8], width: u32, height: u32, degrees: f32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let (sin, cos) = (-degrees.to_radians()).sin_cos();
    let (cx, cy) = ((w as f32 - 1.0) * 0.5, (h as f32 - 1.0) * 0.5);
    let mut out = vec![255; rgba.len()];
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let sx = (cos * dx - sin * dy + cx).round() as isize;
            let sy = (sin * dx + cos * dy + cy).round() as isize;
            if (0..w as isize).contains(&sx) && (0..h as isize).contains(&sy) {
                let src = (sy as usize * w + sx as usize) * 4;
                let dst = (y * w + x) * 4;
                out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
            }
        }
    }
    out
}

fn save_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) {
    let file = std::fs::File::create(path).expect("create diagnostic PNG");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for pixel in rgba.as_chunks::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for channel in &pixel[..3] {
            rgb.push((u32::from(*channel) + 255 - alpha).min(255) as u8);
        }
    }
    encoder
        .write_header()
        .expect("write PNG header")
        .write_image_data(&rgb)
        .expect("write PNG pixels");
}

fn overlay_boxes(
    rgba: &[u8],
    width: u32,
    height: u32,
    words: &[rustbat_ocr::OcrWordConfidence],
) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for (i, word) in words.iter().enumerate() {
        let b = &word.bounds;
        let x0 = (b.x * width as f32).floor().max(0.0) as u32;
        let x1 = ((b.x + b.width) * width as f32).ceil().min(width as f32) as u32;
        let y0 = ((1.0 - b.y - b.height) * height as f32).floor().max(0.0) as u32;
        let y1 = ((1.0 - b.y) * height as f32).ceil().min(height as f32) as u32;
        let color = if i % 2 == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        };
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        for x in x0..x1 {
            for y in [y0, y1 - 1] {
                let at = ((y * width + x) * 4) as usize;
                out[at..at + 4].copy_from_slice(&color);
            }
        }
        for y in y0..y1 {
            for x in [x0, x1 - 1] {
                let at = ((y * width + x) * 4) as usize;
                out[at..at + 4].copy_from_slice(&color);
            }
        }
    }
    out
}

fn eval_fixture(
    runtime: &rustbat_ocr::OcrRuntime,
    label: &str,
    source: &[u8],
    truth: &str,
    dpi: u32,
    diag_dir: &std::path::Path,
) {
    let started = std::time::Instant::now();
    let rendered = PdfRenderer::render_page(
        Arc::new(source.to_vec()),
        0,
        dpi as f32 / 72.0,
        &AtomicBool::new(false),
    )
    .expect("render fixture");
    let result = runtime
        .recognize_rgba_page(
            &rendered.rgba,
            rendered.width,
            rendered.height,
            &AtomicBool::new(false),
        )
        .expect("recognize fixture");
    let recognized = result
        .words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let (cer, wer) = rustbat_ocr::compute_cer_wer(truth, &recognized);
    println!("{label} | {dpi} DPI recognized text: {recognized:?}");
    println!(
        "{label} | {dpi} DPI CER: {cer:.8}, WER: {wer:.8}, word count: {}, elapsed: {} ms",
        result.words.len(),
        started.elapsed().as_millis()
    );
    assert!(cer.is_finite() && wer.is_finite());
    if dpi == 150 {
        let stem = format!("{label}-{dpi}dpi");
        save_png(
            &diag_dir.join(format!("{stem}-rendered.png")),
            rendered.width,
            rendered.height,
            &rendered.rgba,
        );
        let overlaid = overlay_boxes(
            &rendered.rgba,
            rendered.width,
            rendered.height,
            &result.words,
        );
        save_png(
            &diag_dir.join(format!("{stem}-boxes.png")),
            rendered.width,
            rendered.height,
            &overlaid,
        );
        println!(
            "diagnostics: {}-rendered.png and {}-boxes.png ({}x{}, {} boxes)",
            diag_dir.join(&stem).display(),
            diag_dir.join(&stem).display(),
            rendered.width,
            rendered.height,
            result.words.len()
        );
    }
}

#[test]
fn printed_english_ocr_evaluation_at_requested_dpis() {
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let models_dir = workspace_root.join("target/ocr-models");
    let detection = models_dir.join("text-detection.rten");
    let recognition = models_dir.join("text-recognition.rten");
    if !detection.is_file() || !recognition.is_file() {
        eprintln!(
            "skipping real OCR evaluation: local detection and recognition models are required"
        );
        return;
    }
    let diag_dir = workspace_root.join("target/ocr-diag");
    std::fs::create_dir_all(&diag_dir).expect("create diagnostics directory");
    let helvetica = printed_english_pdf();
    let krilla = rustbat_pdf::create_test_pdf(KRILLA_TITLE, &[(KRILLA_HEADING, KRILLA_BODY)])
        .expect("create krilla fixture");
    // create_test_pdf renders only the supplied title and page heading/body; metadata is not painted.
    let paragraphs = simple_lines_pdf(&[
        "RustBat keeps documents clear and searchable.",
        "Printed pages remain easy to read.",
        "Offline tools protect private work.",
    ]);
    let invoice = simple_lines_pdf(&[
        "Invoice 2048",
        "Item Quantity Price Total",
        "Paper 2 4.50 9.00",
        "Folders 3 2.00 6.00",
        "Grand Total 15.00",
    ]);
    let runtime =
        rustbat_ocr::OcrRuntime::load(&detection, &recognition).expect("load offline OCR models");
    for dpi in [72, 96, 120, 144, 150, 200, 300] {
        eval_fixture(
            &runtime,
            "lopdf-helvetica",
            &helvetica,
            HELVETICA_TEXT,
            dpi,
            &diag_dir,
        );
        eval_fixture(
            &runtime,
            "krilla",
            &krilla,
            &format!("{KRILLA_HEADING} {KRILLA_BODY}"),
            dpi,
            &diag_dir,
        );
        eval_fixture(
            &runtime,
            "multi-paragraph",
            &paragraphs,
            PARAGRAPH_TEXT,
            dpi,
            &diag_dir,
        );
        eval_fixture(
            &runtime,
            "invoice-table",
            &invoice,
            INVOICE_TEXT,
            dpi,
            &diag_dir,
        );
    }

    let rendered = PdfRenderer::render_page(
        Arc::new(paragraphs.clone()),
        0,
        300.0 / 72.0,
        &AtomicBool::new(false),
    )
    .expect("render tilted paragraph fixture");
    let tilted = rotate_tilted(&rendered.rgba, rendered.width, rendered.height, 3.0);
    let result = runtime
        .recognize_rgba_page(
            &tilted,
            rendered.width,
            rendered.height,
            &AtomicBool::new(false),
        )
        .expect("recognize 3-degree tilted scan");
    let recognized = result
        .words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let (cer, wer) = rustbat_ocr::compute_cer_wer(PARAGRAPH_TEXT, &recognized);
    println!(
        "tilted-scan +3.0deg | 300 DPI CER: {cer:.8}, WER: {wer:.8}, recognized: {recognized:?}"
    );
    assert!(cer.is_finite() && wer.is_finite());

    // Exercise the detector fallback with a sideways scan, then OCR-overlay and reload it.
    let rendered = PdfRenderer::render_page(
        Arc::new(paragraphs.clone()),
        0,
        150.0 / 72.0,
        &AtomicBool::new(false),
    )
    .expect("render paragraph fixture");
    let (rotated, rw, rh) = rotate_90(&rendered.rgba, rendered.width, rendered.height);
    let rotated_result = runtime
        .recognize_rgba_page(&rotated, rw, rh, &AtomicBool::new(false))
        .expect("recognize rotated scan");
    let rotated_text = rotated_result
        .words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let (cer, wer) = rustbat_ocr::compute_cer_wer(PARAGRAPH_TEXT, &rotated_text);
    println!("rotated-scan | 150 DPI CER: {cer:.8}, WER: {wer:.8}, recognized: {rotated_text:?}");
    assert!(cer < 0.05, "rotated scan CER {cer:.8}: {rotated_text:?}");
    assert!(wer < 0.05, "rotated scan WER {wer:.8}: {rotated_text:?}");
    let (searchable, _) = runtime
        .ocr_rgba_into_pdf(
            &paragraphs,
            0,
            &rendered.rgba,
            rendered.width,
            rendered.height,
            &AtomicBool::new(false),
        )
        .expect("embed recognized text");
    let reloaded = Document::load_mem(&searchable).expect("reload searchable PDF");
    let extracted = reloaded
        .extract_text(&[1])
        .expect("extract searchable text");
    let index = rustbat_search::DocumentSearchIndex::from_pages(vec![extracted]);
    let hits = index
        .search(
            "searchable",
            &rustbat_search::SearchOptions::default(),
            &AtomicBool::new(false),
        )
        .expect("search reloaded text layer");
    assert!(
        !hits.is_empty(),
        "recognized word should be Ctrl+F searchable after PDF reload"
    );
}
