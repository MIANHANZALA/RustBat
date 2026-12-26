//! Offline OCR pipeline interfaces and honest local model status management.

use lopdf::{Document, Object, ObjectId, Stream, dictionary};
use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem};
use rten::Model;
use rten_imageproc::{BoundingRect, RectF, RotatedRect};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const OCR_MODEL_LICENSE: &str = "CC-BY-SA-4.0";
pub const OCR_DETECTION_MODEL_URL: &str =
    "https://huggingface.co/robertknight/ocrs/resolve/main/files/text-detection-ssfbcj81.rten";
pub const OCR_RECOGNITION_MODEL_URL: &str =
    "https://huggingface.co/robertknight/ocrs/resolve/main/files/text-rec-checkpoint-s52qdbqt.rten";
pub const OCR_DETECTION_MODEL_SIZE: u64 = 2_523_564;
pub const OCR_RECOGNITION_MODEL_SIZE: u64 = 9_716_444;
pub const OCR_DETECTION_MODEL_SHA256: &str =
    "614aafabf27c94d386f7aa036c967c2e47e4b9938fa11531ca8f5698c1ca4c36";
pub const OCR_RECOGNITION_MODEL_SHA256: &str =
    "606d9a0414c6b73c99df75b707c11c70d1c8b12e1d4f900922e185fc37bfca65";

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("OCR model for language '{0}' is not installed locally")]
    ModelNotInstalled(String),
    #[error("OCR operation cancelled")]
    Cancelled,
    #[error("OCR input or runtime error: {0}")]
    Runtime(String),
}

pub type Result<T> = std::result::Result<T, OcrError>;

/// On-disk integrity facts for one local OCR model file.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OcrModelFileStatus {
    pub path: PathBuf,
    pub exists: bool,
    pub byte_size: Option<u64>,
    pub sha256: Option<String>,
    pub integrity_matches: bool,
}

/// Disk and checksum status for a detection/recognition model pair.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OcrModelStatus {
    pub detection: OcrModelFileStatus,
    pub recognition: OcrModelFileStatus,
    pub pair_integrity_matches: bool,
}

fn inspect_model_file(path: &Path, expected_sha256: &str) -> OcrModelFileStatus {
    let (byte_size, sha256) = match std::fs::read(path) {
        Ok(bytes) => (Some(bytes.len() as u64), Some(sha256_hex(&bytes))),
        Err(_) => (None, None),
    };
    let exists = byte_size.is_some();
    let integrity_matches = sha256
        .as_deref()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(expected_sha256.trim()));
    OcrModelFileStatus {
        path: path.to_path_buf(),
        exists,
        byte_size,
        sha256,
        integrity_matches,
    }
}

/// Report existence, byte size, computed SHA-256 and expected digest matches.
#[must_use]
pub fn validate_rten_model_pair(
    det_path: &Path,
    rec_path: &Path,
    expected_det_sha256: &str,
    expected_rec_sha256: &str,
) -> OcrModelStatus {
    let detection = inspect_model_file(det_path, expected_det_sha256);
    let recognition = inspect_model_file(rec_path, expected_rec_sha256);
    let pair_integrity_matches = detection.exists
        && recognition.exists
        && detection.integrity_matches
        && recognition.integrity_matches;
    OcrModelStatus {
        detection,
        recognition,
        pair_integrity_matches,
    }
}

static MODEL_IMPORT_ID: AtomicU64 = AtomicU64::new(0);

fn stage_model_copy(src: &Path, temp: &Path, expected_sha256: &str) -> Result<()> {
    std::fs::copy(src, temp)
        .map_err(|err| OcrError::Runtime(format!("cannot copy model {}: {err}", src.display())))?;
    let status = inspect_model_file(temp, expected_sha256);
    if !status.integrity_matches {
        return Err(OcrError::Runtime(format!(
            "SHA-256 mismatch for model {}",
            src.display()
        )));
    }
    Ok(())
}

/// Verify and atomically install a detection/recognition pair into `dest_dir`.
/// Both files are copied to temporary siblings, verified, then renamed into place.
pub fn import_model_pair_to_dir(
    det_src: &Path,
    rec_src: &Path,
    dest_dir: &Path,
    expected_det_sha256: &str,
    expected_rec_sha256: &str,
) -> Result<OcrModelStatus> {
    let source_status =
        validate_rten_model_pair(det_src, rec_src, expected_det_sha256, expected_rec_sha256);
    if !source_status.pair_integrity_matches {
        return Err(OcrError::Runtime(
            "source model pair is missing or has a SHA-256 mismatch".into(),
        ));
    }
    std::fs::create_dir_all(dest_dir)
        .map_err(|err| OcrError::Runtime(format!("cannot create model directory: {err}")))?;
    let det_name = det_src
        .file_name()
        .ok_or_else(|| OcrError::Runtime("detection model source has no filename".into()))?;
    let rec_name = rec_src
        .file_name()
        .ok_or_else(|| OcrError::Runtime("recognition model source has no filename".into()))?;
    let det_dest = dest_dir.join(det_name);
    let rec_dest = dest_dir.join(rec_name);
    if det_dest == rec_dest {
        return Err(OcrError::Runtime(
            "detection and recognition destination paths must differ".into(),
        ));
    }
    let id = MODEL_IMPORT_ID.fetch_add(1, Ordering::Relaxed);
    let det_temp = dest_dir.join(format!(".rustbat-ocr-{id}-detection.tmp"));
    let rec_temp = dest_dir.join(format!(".rustbat-ocr-{id}-recognition.tmp"));
    let result = (|| {
        stage_model_copy(det_src, &det_temp, expected_det_sha256)?;
        stage_model_copy(rec_src, &rec_temp, expected_rec_sha256)?;
        std::fs::rename(&det_temp, &det_dest)
            .map_err(|err| OcrError::Runtime(format!("cannot install detection model: {err}")))?;
        if let Err(err) = std::fs::rename(&rec_temp, &rec_dest) {
            let _ = std::fs::remove_file(&det_dest);
            return Err(OcrError::Runtime(format!(
                "cannot install recognition model: {err}"
            )));
        }
        Ok(validate_rten_model_pair(
            &det_dest,
            &rec_dest,
            expected_det_sha256,
            expected_rec_sha256,
        ))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&det_temp);
        let _ = std::fs::remove_file(&rec_temp);
    }
    result
}

/// Estimate baseline skew from a row-major binary image (dark pixels are zero).
/// The horizontal projection is sheared over a bounded angle range; the angle
/// with the greatest row concentration is returned in degrees.
#[must_use]
pub fn deskew_angle_deg(binary_pixels: &[u8], w: usize, h: usize) -> f32 {
    if w < 2 || h < 2 || w.checked_mul(h) != Some(binary_pixels.len()) {
        return 0.0;
    }
    if !binary_pixels.iter().any(|&pixel| pixel < 128) {
        return 0.0;
    }
    let mut best_angle = 0.0;
    let mut best_score = f64::NEG_INFINITY;
    for step in -40..=40 {
        let angle = step as f32 * 0.25;
        let slope = angle.to_radians().tan();
        let mut projection = vec![0u32; h];
        for (y, row) in binary_pixels.chunks_exact(w).enumerate() {
            for (x, &pixel) in row.iter().enumerate() {
                if pixel < 128 {
                    let shifted =
                        (y as f32 + slope * (x as f32 - (w as f32 - 1.0) / 2.0)).round() as isize;
                    if (0..h as isize).contains(&shifted) {
                        projection[shifted as usize] += 1;
                    }
                }
            }
        }
        let score = projection.iter().map(|&n| f64::from(n).powi(2)).sum();
        if score > best_score {
            best_score = score;
            best_angle = angle;
        }
    }
    best_angle.clamp(-10.0, 10.0)
}

/// Convert RGBA pixels to normalized grayscale RGBA for OCR. Invalid or empty
/// dimensions return an error; uniform images remain uniform without division by zero.
pub fn preprocess_for_ocr_rgba(rgba: &[u8], w: u32, h: u32, deskew: bool) -> Result<Vec<u8>> {
    validate_rgba(rgba, w, h)?;
    let width = w as usize;
    let height = h as usize;
    let mut gray: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114 + 500) / 1000)
                as u8
        })
        .collect();
    let mut sorted = gray.clone();
    sorted.sort_unstable();
    let lo = sorted[(sorted.len() / 100).min(sorted.len() - 1)];
    let hi = sorted[((sorted.len() * 99) / 100).min(sorted.len() - 1)];
    if hi > lo {
        let span = u16::from(hi - lo);
        for pixel in &mut gray {
            *pixel = if *pixel <= lo {
                0
            } else if *pixel >= hi {
                255
            } else {
                ((u16::from(*pixel - lo) * 255 + span / 2) / span) as u8
            };
        }
    }
    if deskew && width >= 2 && height >= 2 {
        let angle = deskew_angle_deg(&gray, width, height);
        if angle.abs() >= 0.125 {
            let radians = -angle.to_radians();
            let (sin, cos) = radians.sin_cos();
            let cx = (width as f32 - 1.0) * 0.5;
            let cy = (height as f32 - 1.0) * 0.5;
            let source = gray.clone();
            for y in 0..height {
                for x in 0..width {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let sx = (cos * dx - sin * dy + cx).round() as isize;
                    let sy = (sin * dx + cos * dy + cy).round() as isize;
                    if (0..width as isize).contains(&sx) && (0..height as isize).contains(&sy) {
                        gray[y * width + x] = source[sy as usize * width + sx as usize];
                    }
                }
            }
        }
    }
    let mut output = Vec::with_capacity(gray.len() * 4);
    for value in gray {
        output.extend_from_slice(&[value, value, value, 255]);
    }
    Ok(output)
}

fn run_pages_sequentially<T>(
    count: usize,
    cancel: &AtomicBool,
    mut process: impl FnMut(usize) -> Result<T>,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<Vec<T>> {
    let mut results = Vec::with_capacity(count);
    for index in 0..count {
        check_cancel(cancel)?;
        results.push(process(index)?);
        on_progress(index + 1, count);
    }
    check_cancel(cancel)?;
    Ok(results)
}

/// Return character and word error rates using Levenshtein edit distance.
/// Empty references have zero error only when the recognized output is empty.
#[must_use]
pub fn compute_cer_wer(reference: &str, recognized: &str) -> (f64, f64) {
    fn distance<T: Eq>(a: &[T], b: &[T]) -> usize {
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, left) in a.iter().enumerate() {
            let mut diagonal = row[0];
            row[0] = i + 1;
            for (j, right) in b.iter().enumerate() {
                let above = row[j + 1];
                row[j + 1] = (row[j] + 1)
                    .min(above + 1)
                    .min(diagonal + usize::from(left != right));
                diagonal = above;
            }
        }
        row[b.len()]
    }
    fn rate<T: Eq>(reference: &[T], recognized: &[T]) -> f64 {
        if reference.is_empty() {
            return if recognized.is_empty() {
                0.0
            } else {
                recognized.len() as f64
            };
        }
        distance(reference, recognized) as f64 / reference.len() as f64
    }
    let reference_chars: Vec<char> = reference.chars().collect();
    let recognized_chars: Vec<char> = recognized.chars().collect();
    let reference_words: Vec<&str> = reference.split_whitespace().collect();
    let recognized_words: Vec<&str> = recognized.split_whitespace().collect();
    (
        rate(&reference_chars, &recognized_chars),
        rate(&reference_words, &recognized_words),
    )
}

/// Check that a pixel-aligned rectangle contains enough dark ink to represent
/// an actual word. Detection models can return boxes over blank page regions.
fn box_has_ink(
    rgb: &[u8],
    image_width: u32,
    image_height: u32,
    bounds: (u32, u32, u32, u32),
) -> bool {
    let (x0, y0, x1, y1) = bounds;
    if x0 >= x1 || y0 >= y1 || x1 > image_width || y1 > image_height {
        return false;
    }
    let area = u64::from(x1 - x0) * u64::from(y1 - y0);
    // Single-pixel artifacts cannot be word boxes. For other boxes, require
    // at least 0.5% pixels below luminance 220, with a minimum of two pixels.
    if area < 2 {
        return false;
    }
    let mut dark_pixels = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((u64::from(y) * u64::from(image_width) + u64::from(x)) * 3) as usize;
            let luminance = (u32::from(rgb[i]) * 299
                + u32::from(rgb[i + 1]) * 587
                + u32::from(rgb[i + 2]) * 114
                + 500)
                / 1000;
            if luminance < 220 {
                dark_pixels += 1;
            }
        }
    }
    dark_pixels >= 2 && dark_pixels as f64 / area as f64 >= 0.005
}

/// Segment clean, upright printed pages into word rectangles using horizontal
/// and vertical ink projections. `None` asks the neural detector to handle a
/// layout that is empty, unusually tall, or otherwise unsuitable.
fn detect_lines_by_projection(
    rgb: &[u8],
    width: u32,
    height: u32,
) -> Option<Vec<Vec<RotatedRect>>> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || w.checked_mul(h)?.checked_mul(3)? != rgb.len() {
        return None;
    }
    let is_ink = |x: usize, y: usize| {
        let i = (y * w + x) * 3;
        (u32::from(rgb[i]) * 299 + u32::from(rgb[i + 1]) * 587 + u32::from(rgb[i + 2]) * 114 + 500)
            / 1000
            < 220
    };
    let mut row_ink = vec![0u32; h];
    for (y, count) in row_ink.iter_mut().enumerate() {
        for x in 0..w {
            *count += u32::from(is_ink(x, y));
        }
    }
    let mut bands = Vec::new();
    let mut y = 0;
    while y < h {
        if row_ink[y] == 0 {
            y += 1;
            continue;
        }
        let start = y;
        while y < h && row_ink[y] > 0 {
            y += 1;
        }
        let mut end = y;
        while y < h {
            let gap_start = y;
            while y < h && row_ink[y] == 0 {
                y += 1;
            }
            if y < h && y - gap_start <= 2 {
                while y < h && row_ink[y] > 0 {
                    y += 1;
                }
                end = y;
            } else {
                break;
            }
        }
        if end - start >= 3 {
            bands.push((start, end));
        }
    }
    if bands.is_empty() || bands.iter().any(|(top, bottom)| bottom - top > h / 4) {
        return None;
    }
    let mut lines = Vec::with_capacity(bands.len());
    for (top, bottom) in bands {
        let line_h = bottom - top;
        let gap_limit = ((line_h as f32 * 0.30).round() as u32).max(3) as usize;
        let mut col_ink = vec![0u32; w];
        for row in top..bottom {
            for (x, count) in col_ink.iter_mut().enumerate() {
                *count += u32::from(is_ink(x, row));
            }
        }
        let mut spans = Vec::new();
        let mut x = 0;
        while x < w {
            if col_ink[x] == 0 {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && col_ink[x] > 0 {
                x += 1;
            }
            let mut end = x;
            while x < w {
                let gap_start = x;
                while x < w && col_ink[x] == 0 {
                    x += 1;
                }
                if x < w && x - gap_start < gap_limit {
                    while x < w && col_ink[x] > 0 {
                        x += 1;
                    }
                    end = x;
                } else {
                    break;
                }
            }
            spans.push((start, end));
        }
        let pad = ((line_h as f32 * 0.18).round() as u32).max(2) as usize;
        let mut line = Vec::with_capacity(spans.len());
        for (left, right) in spans {
            let mut ink_top = bottom;
            let mut ink_bottom = top;
            for row in top..bottom {
                if (left..right).any(|xx| is_ink(xx, row)) {
                    ink_top = ink_top.min(row);
                    ink_bottom = ink_bottom.max(row + 1);
                }
            }
            if ink_top >= ink_bottom {
                continue;
            }
            let l = left.saturating_sub(pad) as f32;
            let r = (right + pad).min(w) as f32;
            let t = ink_top.saturating_sub(pad) as f32;
            let b = (ink_bottom + pad).min(h) as f32;
            line.push(RotatedRect::from_rect(RectF::from_tlbr(t, l, b, r)));
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    (!lines.is_empty()).then_some(lines)
}

/// Rotate a packed RGB image clockwise, returning its new dimensions.
fn rotate_packed_rgb(
    rgb: &[u8],
    width: u32,
    height: u32,
    degrees: u16,
) -> Option<(Vec<u8>, u32, u32)> {
    if !matches!(degrees, 0 | 90 | 180 | 270)
        || (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(3)?
            != rgb.len()
    {
        return None;
    }
    if degrees == 0 {
        return Some((rgb.to_vec(), width, height));
    }
    let (out_width, out_height) = if degrees == 90 || degrees == 270 {
        (height, width)
    } else {
        (width, height)
    };
    let mut output = vec![0; rgb.len()];
    for y in 0..height {
        for x in 0..width {
            let (nx, ny) = match degrees {
                90 => (height - 1 - y, x),
                180 => (width - 1 - x, height - 1 - y),
                270 => (y, width - 1 - x),
                _ => (x, y),
            };
            let src = ((y as usize * width as usize + x as usize) * 3)
                ..((y as usize * width as usize + x as usize) * 3 + 3);
            let dst = ((ny as usize * out_width as usize + nx as usize) * 3)
                ..((ny as usize * out_width as usize + nx as usize) * 3 + 3);
            output[dst].copy_from_slice(&rgb[src]);
        }
    }
    Some((output, out_width, out_height))
}

/// Map a rectangle in a clockwise-rotated image back to normalized original-page coordinates.
fn inverse_rotated_bounds(
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    width: u32,
    height: u32,
    degrees: u16,
) -> (f32, f32, f32, f32) {
    let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
    let mapped = corners.map(|(u, v)| match degrees {
        90 => (v, height as f32 - u),
        180 => (width as f32 - u, height as f32 - v),
        270 => (width as f32 - v, u),
        _ => (u, v),
    });
    let x0 = mapped
        .iter()
        .map(|p| p.0)
        .fold(f32::INFINITY, f32::min)
        .clamp(0.0, width as f32);
    let x1 = mapped
        .iter()
        .map(|p| p.0)
        .fold(f32::NEG_INFINITY, f32::max)
        .clamp(0.0, width as f32);
    let y0 = mapped
        .iter()
        .map(|p| p.1)
        .fold(f32::INFINITY, f32::min)
        .clamp(0.0, height as f32);
    let y1 = mapped
        .iter()
        .map(|p| p.1)
        .fold(f32::NEG_INFINITY, f32::max)
        .clamp(0.0, height as f32);
    (
        x0 / width as f32,
        1.0 - y1 / height as f32,
        (x1 - x0) / width as f32,
        (y1 - y0) / height as f32,
    )
}

/// Rotate an RGB page by a small counter-clockwise correction angle. Pixels
/// outside the source are filled white so the OCR detector sees page margins.
fn rotate_small_angle(rgb: &[u8], width: u32, height: u32, degrees: f32) -> Option<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    if w < 2 || h < 2 || w.checked_mul(h)?.checked_mul(3)? != rgb.len() {
        return None;
    }
    let mut output = vec![255; rgb.len()];
    let (sin, cos) = (-degrees.to_radians()).sin_cos();
    let (cx, cy) = ((w as f32 - 1.0) * 0.5, (h as f32 - 1.0) * 0.5);
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let sx = (cos * dx - sin * dy + cx).round() as isize;
            let sy = (sin * dx + cos * dy + cy).round() as isize;
            if (0..w as isize).contains(&sx) && (0..h as isize).contains(&sy) {
                let src = (sy as usize * w + sx as usize) * 3;
                let dst = (y * w + x) * 3;
                output[dst..dst + 3].copy_from_slice(&rgb[src..src + 3]);
            }
        }
    }
    Some(output)
}

fn horizontal_projection_sharpness(rgb: &[u8], width: u32, height: u32) -> f64 {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(3)) != Some(rgb.len()) {
        return 0.0;
    }
    let mut rows = vec![0u32; h];
    for (i, pixel) in rgb.as_chunks::<3>().0.iter().enumerate() {
        let luminance = (u32::from(pixel[0]) * 299
            + u32::from(pixel[1]) * 587
            + u32::from(pixel[2]) * 114
            + 500)
            / 1000;
        rows[i / w] += u32::from(luminance < 220);
    }
    rows.iter().map(|&n| f64::from(n).powi(2)).sum()
}

/// Search a bounded small-angle range, first coarsely and then at quarter-degree
/// resolution around the best candidate. Called only for weak upright results.
fn estimate_small_skew(rgb: &[u8], width: u32, height: u32) -> f32 {
    let mut best = (0.0f32, horizontal_projection_sharpness(rgb, width, height));
    for step in -5..=5 {
        let angle = step as f32;
        let candidate = rotate_small_angle(rgb, width, height, angle).expect("validated RGB image");
        let score = horizontal_projection_sharpness(&candidate, width, height);
        if score > best.1 {
            best = (angle, score);
        }
    }
    let coarse = best.0;
    for step in -4..=4 {
        let angle = (coarse + step as f32 * 0.25).clamp(-5.0, 5.0);
        let candidate = rotate_small_angle(rgb, width, height, angle).expect("validated RGB image");
        let score = horizontal_projection_sharpness(&candidate, width, height);
        if score > best.1 {
            best = (angle, score);
        }
    }
    best.0
}

fn inverse_small_angle_bounds(
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    width: u32,
    height: u32,
    degrees: f32,
) -> (f32, f32, f32, f32) {
    let (cx, cy) = ((width as f32 - 1.0) * 0.5, (height as f32 - 1.0) * 0.5);
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mapped = [(left, top), (right, top), (left, bottom), (right, bottom)].map(|(x, y)| {
        (
            cos * (x - cx) - sin * (y - cy) + cx,
            sin * (x - cx) + cos * (y - cy) + cy,
        )
    });
    let x0 = mapped
        .iter()
        .map(|p| p.0)
        .fold(f32::INFINITY, f32::min)
        .clamp(0.0, width as f32);
    let x1 = mapped
        .iter()
        .map(|p| p.0)
        .fold(f32::NEG_INFINITY, f32::max)
        .clamp(0.0, width as f32);
    let y0 = mapped
        .iter()
        .map(|p| p.1)
        .fold(f32::INFINITY, f32::min)
        .clamp(0.0, height as f32);
    let y1 = mapped
        .iter()
        .map(|p| p.1)
        .fold(f32::NEG_INFINITY, f32::max)
        .clamp(0.0, height as f32);
    (
        x0 / width as f32,
        1.0 - y1 / height as f32,
        (x1 - x0) / width as f32,
        (y1 - y0) / height as f32,
    )
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OcrWordConfidence {
    pub text: String,
    pub confidence: f32,
    pub bounds: RecognizedWordBox,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OcrPageResult {
    pub page: usize,
    pub words: Vec<OcrWordConfidence>,
    pub average_confidence: f32,
}

/// Offline neural OCR runtime backed by locally installed RTEN models.
pub struct OcrRuntime {
    engine: OcrEngine,
}

impl OcrRuntime {
    /// Load detection and recognition weights from local RTEN files.
    pub fn load(detection_model: &Path, recognition_model: &Path) -> Result<Self> {
        for path in [detection_model, recognition_model] {
            if !path.is_file() {
                return Err(OcrError::ModelNotInstalled(path.display().to_string()));
            }
        }
        let detection = Model::load_file(detection_model)
            .map_err(|err| OcrError::Runtime(format!("invalid detection model: {err}")))?;
        let recognition = Model::load_file(recognition_model)
            .map_err(|err| OcrError::Runtime(format!("invalid recognition model: {err}")))?;
        let engine = OcrEngine::new(OcrEngineParams {
            detection_model: Some(detection),
            recognition_model: Some(recognition),
            ..Default::default()
        })
        .map_err(|err| OcrError::Runtime(format!("cannot initialize OCR models: {err}")))?;
        Ok(Self { engine })
    }

    /// Run local detection and recognition on an RGBA image.
    pub fn recognize_rgba_page(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        cancel: &AtomicBool,
    ) -> Result<OcrPageResult> {
        check_cancel(cancel)?;
        validate_rgba(rgba, width, height)?;
        // hayro's pixmap stores premultiplied RGBA. Composite those channels over
        // white (C + 255 * (1 - alpha)) before passing packed RGB to ocrs.
        let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
        for pixel in rgba.as_chunks::<4>().0 {
            let alpha = u32::from(pixel[3]);
            for &channel in &pixel[..3] {
                rgb.push((u32::from(channel) + 255 - alpha).min(255) as u8);
            }
        }
        if !rgb.as_chunks::<3>().0.iter().any(|pixel| {
            (u32::from(pixel[0]) * 299
                + u32::from(pixel[1]) * 587
                + u32::from(pixel[2]) * 114
                + 500)
                / 1000
                < 220
        }) {
            return Ok(OcrPageResult {
                page: 0,
                words: Vec::new(),
                average_confidence: 0.0,
            });
        }
        let mut best_words = Vec::new();
        for degrees in [0, 90, 270, 180] {
            check_cancel(cancel)?;
            let (oriented, ow, oh) = rotate_packed_rgb(&rgb, width, height, degrees)
                .ok_or_else(|| OcrError::Runtime("cannot rotate OCR image".into()))?;
            let source = ImageSource::from_bytes(&oriented, (ow, oh))
                .map_err(|err| OcrError::Runtime(err.to_string()))?;
            let input = self
                .engine
                .prepare_input(source)
                .map_err(|err| OcrError::Runtime(err.to_string()))?;
            let projected_lines = detect_lines_by_projection(&oriented, ow, oh);
            let projection_weak = projected_lines.as_ref().is_none_or(|lines| {
                lines.is_empty()
                    || (lines.len() == 1
                        && oh > 8
                        && lines[0].iter().any(|rect| {
                            let bounds = rect.bounding_rect();
                            bounds.bottom() - bounds.top() > oh as f32 * 0.12
                        }))
            });
            let lines = if let Some(lines) = projected_lines {
                lines
            } else {
                let detected = self
                    .engine
                    .detect_words(&input)
                    .map_err(|err| OcrError::Runtime(err.to_string()))?;
                self.engine.find_text_lines(&input, &detected)
            };
            let recognized = self
                .engine
                .recognize_text(&input, &lines)
                .map_err(|err| OcrError::Runtime(err.to_string()))?;
            let mut words = Vec::new();
            for line in recognized.into_iter().flatten() {
                for word in line.words() {
                    let text = word.to_string();
                    if text.is_empty() {
                        continue;
                    }
                    let bounds = word.bounding_rect();
                    let (left, top, right, bottom) = (
                        bounds.left() as f32,
                        bounds.top() as f32,
                        bounds.right() as f32,
                        bounds.bottom() as f32,
                    );
                    let px = (
                        left.floor().max(0.0) as u32,
                        top.floor().max(0.0) as u32,
                        right.ceil().min(ow as f32).max(0.0) as u32,
                        bottom.ceil().min(oh as f32).max(0.0) as u32,
                    );
                    let area =
                        u64::from(px.2.saturating_sub(px.0)) * u64::from(px.3.saturating_sub(px.1));
                    if !box_has_ink(&oriented, ow, oh, px)
                        || (text.chars().count() <= 2
                            && area as f64 > (ow as f64 * oh as f64 * 0.5))
                    {
                        continue;
                    }
                    let (x, y, w, h) =
                        inverse_rotated_bounds(left, top, right, bottom, width, height, degrees);
                    words.push(OcrWordConfidence {
                        text: text.clone(),
                        confidence: 0.0,
                        bounds: RecognizedWordBox {
                            text,
                            x,
                            y,
                            width: w,
                            height: h,
                        },
                    });
                }
            }
            if words.iter().map(|w| w.text.chars().count()).sum::<usize>()
                > best_words
                    .iter()
                    .map(|w: &OcrWordConfidence| w.text.chars().count())
                    .sum::<usize>()
            {
                best_words = words;
            }
            // Keep the normal 0-degree path exactly one inference when it is
            // healthy. A skew retry is only paid for weak projection or <4 chars.
            if degrees == 0 {
                let upright_chars = best_words
                    .iter()
                    .map(|w| w.text.chars().count())
                    .sum::<usize>();
                if projection_weak || upright_chars < 4 {
                    let skew = estimate_small_skew(&oriented, ow, oh);
                    if skew.abs() >= 0.25 {
                        let straightened = rotate_small_angle(&oriented, ow, oh, skew)
                            .ok_or_else(|| OcrError::Runtime("cannot deskew OCR image".into()))?;
                        let source = ImageSource::from_bytes(&straightened, (ow, oh))
                            .map_err(|err| OcrError::Runtime(err.to_string()))?;
                        let input = self
                            .engine
                            .prepare_input(source)
                            .map_err(|err| OcrError::Runtime(err.to_string()))?;
                        let lines = if let Some(lines) =
                            detect_lines_by_projection(&straightened, ow, oh)
                        {
                            lines
                        } else {
                            let detected = self
                                .engine
                                .detect_words(&input)
                                .map_err(|err| OcrError::Runtime(err.to_string()))?;
                            self.engine.find_text_lines(&input, &detected)
                        };
                        let recognized = self
                            .engine
                            .recognize_text(&input, &lines)
                            .map_err(|err| OcrError::Runtime(err.to_string()))?;
                        let mut deskewed_words = Vec::new();
                        for line in recognized.into_iter().flatten() {
                            for word in line.words() {
                                let text = word.to_string();
                                if text.is_empty() {
                                    continue;
                                }
                                let bounds = word.bounding_rect();
                                let (left, top, right, bottom) = (
                                    bounds.left() as f32,
                                    bounds.top() as f32,
                                    bounds.right() as f32,
                                    bounds.bottom() as f32,
                                );
                                let px = (
                                    left.floor().max(0.0) as u32,
                                    top.floor().max(0.0) as u32,
                                    right.ceil().min(ow as f32).max(0.0) as u32,
                                    bottom.ceil().min(oh as f32).max(0.0) as u32,
                                );
                                let area = u64::from(px.2.saturating_sub(px.0))
                                    * u64::from(px.3.saturating_sub(px.1));
                                if !box_has_ink(&straightened, ow, oh, px)
                                    || (text.chars().count() <= 2
                                        && area as f64 > ow as f64 * oh as f64 * 0.5)
                                {
                                    continue;
                                }
                                let (x, y, w, h) = inverse_small_angle_bounds(
                                    left, top, right, bottom, width, height, skew,
                                );
                                deskewed_words.push(OcrWordConfidence {
                                    text: text.clone(),
                                    confidence: 0.0,
                                    bounds: RecognizedWordBox {
                                        text,
                                        x,
                                        y,
                                        width: w,
                                        height: h,
                                    },
                                });
                            }
                        }
                        if deskewed_words
                            .iter()
                            .map(|w| w.text.chars().count())
                            .sum::<usize>()
                            > best_words
                                .iter()
                                .map(|w| w.text.chars().count())
                                .sum::<usize>()
                        {
                            best_words = deskewed_words;
                        }
                    }
                }
            }
            // Keep the upright fast path: only test other orientations when it produced almost nothing.
            if degrees == 0
                && !projection_weak
                && best_words
                    .iter()
                    .map(|w| w.text.chars().count())
                    .sum::<usize>()
                    >= 4
            {
                break;
            }
        }
        let words = best_words;
        Ok(OcrPageResult {
            page: 0,
            words,
            average_confidence: 0.0,
        })
    }

    /// Run OCR and return a PDF content stream containing invisible recognized text.
    pub fn recognize_to_text_layer(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        page_w_pt: f32,
        page_h_pt: f32,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>> {
        let result = self.recognize_rgba_page(rgba, width, height, cancel)?;
        let boxes: Vec<_> = result
            .words
            .into_iter()
            .map(|word| RecognizedWordBox {
                text: word.text,
                x: word.bounds.x * page_w_pt,
                y: word.bounds.y * page_h_pt,
                width: word.bounds.width * page_w_pt,
                height: word.bounds.height * page_h_pt,
            })
            .collect();
        Ok(build_searchable_text_layer(page_w_pt, page_h_pt, &boxes)?.into_bytes())
    }

    /// Recognize an RGBA page, then append its invisible text layer to the PDF.
    pub fn ocr_rgba_into_pdf(
        &self,
        pdf_bytes: &[u8],
        page_index: usize,
        rgba: &[u8],
        width: u32,
        height: u32,
        cancel: &AtomicBool,
    ) -> Result<(Vec<u8>, OcrPageResult)> {
        let mut result = self.recognize_rgba_page(rgba, width, height, cancel)?;
        result.page = page_index;
        let (page_width, page_height) = pdf_page_size(pdf_bytes, page_index)?;
        let boxes = result
            .words
            .iter()
            .map(|word| RecognizedWordBox {
                text: word.text.clone(),
                x: word.bounds.x * page_width,
                y: word.bounds.y * page_height,
                width: word.bounds.width * page_width,
                height: word.bounds.height * page_height,
            })
            .collect::<Vec<_>>();
        let layer = build_searchable_text_layer(page_width, page_height, &boxes)?;
        let output = embed_text_layer_into_pdf(pdf_bytes, page_index, layer.as_bytes())?;
        Ok((output, result))
    }

    /// Sequentially OCR the supplied pages and append each invisible text layer.
    pub fn ocr_rgba_pages_into_pdf(
        &self,
        pdf_bytes: &[u8],
        pages: &[(usize, &[u8], u32, u32)],
        cancel: &AtomicBool,
        on_progress: impl FnMut(usize, usize),
    ) -> Result<(Vec<u8>, Vec<OcrPageResult>)> {
        let mut output = pdf_bytes.to_vec();
        let results = run_pages_sequentially(
            pages.len(),
            cancel,
            |idx| {
                let (page_index, rgba, width, height) = pages[idx];
                let (updated, result) =
                    self.ocr_rgba_into_pdf(&output, page_index, rgba, width, height, cancel)?;
                output = updated;
                Ok(result)
            },
            on_progress,
        )?;
        Ok((output, results))
    }
}

/// Find the conventional local detection and recognition model files.
#[must_use]
pub fn discover_local_models(models_dir: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let detection = models_dir.join("text-detection.rten");
    let recognition = models_dir.join("text-recognition.rten");
    (
        detection.is_file().then_some(detection),
        recognition.is_file().then_some(recognition),
    )
}

/// Append an invisible text content stream to a PDF page while keeping its existing content.
pub fn embed_text_layer_into_pdf(
    pdf_bytes: &[u8],
    page_index: usize,
    text_layer_ops: &[u8],
) -> Result<Vec<u8>> {
    let mut document = Document::load_mem(pdf_bytes)
        .map_err(|err| OcrError::Runtime(format!("cannot load PDF: {err}")))?;
    let page_id = document
        .get_pages()
        .values()
        .nth(page_index)
        .copied()
        .ok_or_else(|| OcrError::Runtime(format!("PDF page index {page_index} is out of range")))?;

    let resources_obj = document
        .get_object(page_id)
        .and_then(Object::as_dict)
        .map_err(|err| OcrError::Runtime(format!("invalid PDF page: {err}")))?
        .get(b"Resources")
        .cloned()
        .ok();
    let resources = match resources_obj {
        Some(Object::Reference(id)) => document_object_dict_clone(&document, id)?,
        Some(Object::Dictionary(dict)) => dict,
        _ => lopdf::Dictionary::new(),
    };
    let mut resources = resources;
    let fonts_obj = resources.get(b"Font").cloned().ok();
    let fonts = match fonts_obj {
        Some(Object::Reference(id)) => document_object_dict_clone(&document, id)?,
        Some(Object::Dictionary(dict)) => dict,
        _ => lopdf::Dictionary::new(),
    };
    let mut fonts = fonts;
    let mut font_name = "RBOcrF1".to_owned();
    let mut suffix = 1usize;
    while fonts.has(font_name.as_bytes()) {
        font_name = format!("RBOcrF{suffix}");
        suffix += 1;
    }
    let font_id = document.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding"
    });
    fonts.set(font_name.as_bytes(), Object::Reference(font_id));
    resources.set("Font", Object::Dictionary(fonts));
    let page = document
        .get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(|err| OcrError::Runtime(format!("invalid PDF page: {err}")))?;
    page.set("Resources", Object::Dictionary(resources));

    let font_reference = b"/F1 ";
    let font_replacement = format!("/{font_name} ");
    let mut renamed_ops = Vec::with_capacity(text_layer_ops.len());
    let mut index = 0;
    while index < text_layer_ops.len() {
        if text_layer_ops[index..].starts_with(font_reference) {
            renamed_ops.extend_from_slice(font_replacement.as_bytes());
            index += font_reference.len();
        } else {
            renamed_ops.push(text_layer_ops[index]);
            index += 1;
        }
    }
    let stream_id = document.add_object(Stream::new(lopdf::Dictionary::new(), renamed_ops));
    let page = document
        .get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(|err| OcrError::Runtime(format!("invalid PDF page: {err}")))?;
    let prior_contents = page.get(b"Contents").cloned().ok();
    let contents = match prior_contents {
        Some(Object::Array(mut ids)) => {
            ids.push(Object::Reference(stream_id));
            Object::Array(ids)
        }
        Some(Object::Reference(id)) => {
            Object::Array(vec![Object::Reference(id), Object::Reference(stream_id)])
        }
        Some(other) => Object::Array(vec![other, Object::Reference(stream_id)]),
        None => Object::Reference(stream_id),
    };
    page.set("Contents", contents);
    let mut output = Vec::new();
    document
        .save_to(&mut output)
        .map_err(|err| OcrError::Runtime(format!("cannot save PDF: {err}")))?;
    Ok(output)
}

fn document_object_dict_clone(document: &Document, id: ObjectId) -> Result<lopdf::Dictionary> {
    document
        .get_object(id)
        .and_then(Object::as_dict)
        .cloned()
        .map_err(|err| OcrError::Runtime(format!("invalid PDF resource dictionary: {err}")))
}

fn pdf_page_size(pdf_bytes: &[u8], page_index: usize) -> Result<(f32, f32)> {
    let document = Document::load_mem(pdf_bytes)
        .map_err(|err| OcrError::Runtime(format!("cannot load PDF: {err}")))?;
    let page_id = document
        .get_pages()
        .values()
        .nth(page_index)
        .copied()
        .ok_or_else(|| OcrError::Runtime(format!("PDF page index {page_index} is out of range")))?;
    let page = document
        .get_object(page_id)
        .and_then(Object::as_dict)
        .map_err(|err| OcrError::Runtime(format!("invalid PDF page: {err}")))?;
    let media_box = page
        .get(b"MediaBox")
        .ok()
        .and_then(|obj| obj.as_array().ok())
        .ok_or_else(|| OcrError::Runtime("PDF page has no MediaBox".into()))?;
    if media_box.len() != 4 {
        return Err(OcrError::Runtime("invalid PDF MediaBox".into()));
    }
    let nums = media_box
        .iter()
        .map(|obj| obj.as_float().or_else(|_| obj.as_i64().map(|v| v as f32)))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|err| OcrError::Runtime(format!("invalid PDF MediaBox: {err}")))?;
    Ok((nums[2] - nums[0], nums[3] - nums[1]))
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(OcrError::Cancelled)
    } else {
        Ok(())
    }
}

fn validate_rgba(rgba: &[u8], width: u32, height: u32) -> Result<()> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if width == 0 || height == 0 || expected != Some(rgba.len()) {
        return Err(OcrError::Runtime("invalid or empty RGBA image".into()));
    }
    Ok(())
}

/// Compare a local model file's SHA-256 digest with the expected hexadecimal digest.
pub fn verify_model_checksum(path: &Path, expected_sha256: &str) -> Result<bool> {
    let mut file = std::fs::File::open(path).map_err(|_| OcrError::Cancelled)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|_| OcrError::Cancelled)?;
    Ok(sha256_hex(&bytes).eq_ignore_ascii_case(expected_sha256.trim()))
}

/// Grayscale conversion followed by Otsu thresholding. Returns 0/255 pixels and threshold.
#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn preprocess_rgba_grayscale_otsu(
    rgba: &[u8],
    width: usize,
    height: usize,
) -> Result<(Vec<u8>, u8)> {
    let count = width.checked_mul(height).ok_or(OcrError::Cancelled)?;
    if count == 0 || rgba.len() != count.checked_mul(4).ok_or(OcrError::Cancelled)? {
        return Err(OcrError::Cancelled);
    }
    let gray: Vec<u8> = rgba
        .chunks_exact(4)
        .map(|p| {
            ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114 + 500) / 1000)
                as u8
        })
        .collect();
    let mut hist = [0u64; 256];
    for &v in &gray {
        hist[usize::from(v)] += 1;
    }
    let total_sum: f64 = gray.iter().map(|&v| f64::from(v)).sum();
    let mut bg_sum = 0.0;
    let mut bg_count = 0u64;
    let mut best = -1.0;
    let mut threshold = 0u8;
    for (i, &n) in hist.iter().enumerate() {
        bg_count += n;
        if bg_count == 0 {
            continue;
        }
        let fg_count = count as u64 - bg_count;
        if fg_count == 0 {
            break;
        }
        bg_sum += i as f64 * n as f64;
        let mean_bg = bg_sum / bg_count as f64;
        let mean_fg = (total_sum - bg_sum) / fg_count as f64;
        let variance = bg_count as f64 * fg_count as f64 * (mean_bg - mean_fg).powi(2);
        if variance > best {
            best = variance;
            threshold = i as u8;
        }
    }
    let binary = gray
        .into_iter()
        .map(|v| if v > threshold { 255 } else { 0 })
        .collect();
    Ok((binary, threshold))
}

#[allow(clippy::chunks_exact_to_as_chunks)]
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bits = (msg.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let a = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let b = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(a)
                .wrapping_add(w[i - 7])
                .wrapping_add(b);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut z) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = z
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            (a, b, c, d, e, f, g, z) = (t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g);
        }
        for (x, v) in h.iter_mut().zip([a, b, c, d, e, f, g, z]) {
            *x = x.wrapping_add(v);
        }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

/// Local model catalog entry. Metadata is descriptive; installed reflects disk state.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OcrModelInfo {
    pub language: OcrLanguage,
    pub license: String,
    pub filename: String,
    pub sha256_hint: Option<String>,
    pub installed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OcrModelArtifact {
    pub role: String,
    pub url: String,
    pub filename: String,
    pub license: String,
    pub byte_size: u64,
    pub sha256: String,
}

#[must_use]
pub fn official_english_model_artifacts() -> [OcrModelArtifact; 2] {
    [
        OcrModelArtifact {
            role: "text detection".into(),
            url: OCR_DETECTION_MODEL_URL.into(),
            filename: "text-detection.rten".into(),
            license: OCR_MODEL_LICENSE.into(),
            byte_size: OCR_DETECTION_MODEL_SIZE,
            sha256: OCR_DETECTION_MODEL_SHA256.into(),
        },
        OcrModelArtifact {
            role: "text recognition".into(),
            url: OCR_RECOGNITION_MODEL_URL.into(),
            filename: "text-recognition.rten".into(),
            license: OCR_MODEL_LICENSE.into(),
            byte_size: OCR_RECOGNITION_MODEL_SIZE,
            sha256: OCR_RECOGNITION_MODEL_SHA256.into(),
        },
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OcrProgress {
    pub completed_pages: usize,
    pub total_pages: usize,
    pub current_page: Option<usize>,
    pub message: String,
}

/// A recognized word and its PDF-point bounding box (origin at bottom-left).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RecognizedWordBox {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Catalog the supported local models without downloading or inventing OCR output.
#[must_use]
pub fn list_installed_models(models_dir: &Path) -> Vec<OcrModelInfo> {
    [
        OcrLanguage::English,
        OcrLanguage::Urdu,
        OcrLanguage::Arabic,
        OcrLanguage::Hindi,
        OcrLanguage::French,
        OcrLanguage::Spanish,
        OcrLanguage::German,
        OcrLanguage::Chinese,
    ]
    .into_iter()
    .map(|language| {
        let filename = format!("{}.rten", language.code());
        OcrModelInfo {
            language,
            license: "Model license varies by pack".into(),
            installed: models_dir.join(&filename).is_file(),
            filename,
            sha256_hint: None,
        }
    })
    .collect()
}

/// Build an invisible PDF text overlay from OCR results supplied by a real recognizer.
pub fn build_searchable_text_layer(
    page_width_pt: f32,
    page_height_pt: f32,
    boxes: &[RecognizedWordBox],
) -> Result<String> {
    if !page_width_pt.is_finite()
        || !page_height_pt.is_finite()
        || page_width_pt <= 0.0
        || page_height_pt <= 0.0
    {
        return Err(OcrError::Cancelled);
    }
    let mut valid = Vec::new();
    for word in boxes {
        if word.text.is_empty() {
            continue;
        }
        if ![word.x, word.y, word.width, word.height]
            .iter()
            .all(|v| v.is_finite())
            || word.width <= 0.0
            || word.height <= 0.0
        {
            continue;
        }
        let text = word
            .text
            .chars()
            .filter(|c| !c.is_control())
            .map(|c| if c.is_ascii() { c } else { '?' })
            .collect::<String>();
        if text.is_empty() {
            continue;
        }
        let size = word.height.clamp(1.0, page_height_pt);
        let escaped = text
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        valid.push((
            word.x.clamp(0.0, page_width_pt),
            word.y.clamp(0.0, page_height_pt),
            size,
            escaped,
        ));
    }
    // Group by baseline (PDF y increases upward), then emit each row in reading order.
    valid.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.total_cmp(&b.0)));
    let mut rows: Vec<Vec<(f32, f32, f32, String)>> = Vec::new();
    for word in valid {
        let baseline_tolerance = (word.2 * 0.5).max(2.0);
        if let Some(row) = rows
            .last_mut()
            .filter(|row| (row[0].1 - word.1).abs() <= baseline_tolerance)
        {
            row.push(word);
        } else {
            rows.push(vec![word]);
        }
    }
    let mut stream = String::from("BT\n3 Tr\n");
    for mut row in rows {
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (_, y, size, _) = &row[0];
        let line = row
            .iter()
            .map(|w| w.3.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        stream.push_str(&format!(
            "/F1 {size:.2} Tf\n1 0 0 1 {:.2} {:.2} Tm\n({line} ) Tj\n",
            row[0].0, y
        ));
    }
    stream.push_str("ET\n");
    Ok(stream)
}

/// Languages planned for offline OCR packs.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum OcrLanguage {
    English,
    Urdu,
    Arabic,
    Hindi,
    French,
    Spanish,
    German,
    Chinese,
}

impl OcrLanguage {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "eng",
            Self::Urdu => "urd",
            Self::Arabic => "ara",
            Self::Hindi => "hin",
            Self::French => "fra",
            Self::Spanish => "spa",
            Self::German => "deu",
            Self::Chinese => "chi",
        }
    }
}

/// Availability status of local OCR model weights on disk.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ModelStatus {
    Installed(PathBuf),
    NotInstalled,
}

/// Check whether local model files exist under `models_dir` without network calls.
#[must_use]
pub fn check_model_status(models_dir: &std::path::Path, lang: OcrLanguage) -> ModelStatus {
    let candidate = models_dir.join(format!("{}.rten", lang.code()));
    if candidate.is_file() {
        ModelStatus::Installed(candidate)
    } else {
        ModelStatus::NotInstalled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_rgb_rotation_preserves_pixels_for_all_quarter_turns() {
        let src = vec![1, 0, 0, 2, 0, 0, 3, 0, 0, 4, 0, 0, 5, 0, 0, 6, 0, 0];
        let (r0, w0, h0) = rotate_packed_rgb(&src, 3, 2, 0).unwrap();
        assert_eq!((w0, h0, r0), (3, 2, src.clone()));
        let (r90, w90, h90) = rotate_packed_rgb(&src, 3, 2, 90).unwrap();
        assert_eq!((w90, h90), (2, 3));
        assert_eq!(
            r90.as_chunks::<3>()
                .0
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            [4, 1, 5, 2, 6, 3]
        );
        let (r180, _, _) = rotate_packed_rgb(&src, 3, 2, 180).unwrap();
        assert_eq!(
            r180.as_chunks::<3>()
                .0
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            [6, 5, 4, 3, 2, 1]
        );
        let (r270, _, _) = rotate_packed_rgb(&src, 3, 2, 270).unwrap();
        assert_eq!(
            r270.as_chunks::<3>()
                .0
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            [3, 6, 2, 5, 1, 4]
        );
        assert!(rotate_packed_rgb(&src, 3, 2, 45).is_none());
    }

    #[test]
    fn inverse_rotated_boxes_map_to_original_normalized_page() {
        for degrees in [0, 90, 180, 270] {
            let (x, y, w, h) = inverse_rotated_bounds(1.0, 2.0, 3.0, 4.0, 10, 8, degrees);
            let expected = match degrees {
                0 => (0.1, 0.5, 0.2, 0.25),
                90 => (0.2, 0.125, 0.2, 0.25),
                180 => (0.7, 0.25, 0.2, 0.25),
                270 => (0.6, 0.625, 0.2, 0.25),
                _ => unreachable!(),
            };
            for (actual, expected) in [x, y, w, h]
                .into_iter()
                .zip([expected.0, expected.1, expected.2, expected.3])
            {
                assert!(
                    (actual - expected).abs() < 1e-6,
                    "{degrees}°: {actual} != {expected}"
                );
            }
        }
    }
    fn paint_rect(rgb: &mut [u8], width: u32, left: u32, top: u32, right: u32, bottom: u32) {
        for y in top..bottom {
            for x in left..right {
                let i = ((y * width + x) * 3) as usize;
                rgb[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
    }

    #[test]
    fn projection_segmentation_returns_none_for_blank_page() {
        assert!(detect_lines_by_projection(&vec![255; 100 * 80 * 3], 100, 80).is_none());
    }

    #[test]
    fn projection_segmentation_orders_two_lines_and_words() {
        let (w, h) = (120, 60);
        let mut rgb = vec![255; (w * h * 3) as usize];
        for (left, right) in [(8, 20), (32, 44), (70, 84)] {
            paint_rect(&mut rgb, w, left, 8, right, 14);
        }
        for (left, right) in [(12, 24), (40, 53)] {
            paint_rect(&mut rgb, w, left, 35, right, 41);
        }
        let lines = detect_lines_by_projection(&rgb, w, h).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].len(), 3);
        assert_eq!(lines[1].len(), 2);
        let lefts: Vec<_> = lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|r| r.bounding_rect().left())
                    .collect::<Vec<_>>()
            })
            .collect();
        assert!(lefts[0][0] < lefts[0][1] && lefts[0][1] < lefts[0][2]);
        assert!(lefts[1][0] < lefts[1][1]);
        assert!(lines[0][0].bounding_rect().top() < lines[1][0].bounding_rect().top());
    }

    #[test]
    fn projection_segmentation_falls_back_for_full_height_block() {
        let (w, h) = (40, 80);
        let mut rgb = vec![255; (w * h * 3) as usize];
        paint_rect(&mut rgb, w, 8, 0, 30, h);
        assert!(detect_lines_by_projection(&rgb, w, h).is_none());
    }

    fn fixture_dir(name: &str) -> PathBuf {
        let id = MODEL_IMPORT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("rustbat-ocr-{name}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ink_density_filter_rejects_blank_and_tiny_boxes_but_keeps_text_ink() {
        let (width, height) = (20, 10);
        let mut rgb = vec![255; width * height * 3];
        assert!(!box_has_ink(
            &rgb,
            width as u32,
            height as u32,
            (0, 0, 10, 10)
        ));
        assert!(!box_has_ink(
            &rgb,
            width as u32,
            height as u32,
            (0, 0, 1, 1)
        ));

        // A sparse rasterized glyph in a normal word-sized box clears the
        // 0.5% threshold, while an otherwise blank large box does not.
        for (x, y) in [(2usize, 2usize), (3, 2), (2, 3), (4, 4), (5, 5), (7, 6)] {
            let at = (y * width + x) * 3;
            rgb[at..at + 3].fill(0);
        }
        assert!(box_has_ink(
            &rgb,
            width as u32,
            height as u32,
            (0, 0, 10, 10)
        ));
        assert!(!box_has_ink(
            &vec![255; 60 * 60 * 3],
            60,
            60,
            (0, 0, 60, 60)
        ));
        assert!(!box_has_ink(
            &rgb,
            width as u32,
            height as u32,
            (19, 0, 21, 1)
        ));
    }

    fn one_page_pdf() -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier"
        });
        let pages_id = doc.add_object(dictionary! {
            "Type" => "Pages", "Kids" => Vec::<Object>::new(), "Count" => 0,
        });
        let content_id = doc.add_object(Stream::new(
            lopdf::Dictionary::new(),
            b"BT /F1 12 Tf (Existing) Tj ET".to_vec(),
        ));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => Object::Reference(pages_id),
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 200.into()],
            "Resources" => dictionary! {"Font" => dictionary! {"F1" => Object::Reference(font_id)}},
            "Contents" => Object::Reference(content_id),
            "Annots" => vec![],
        });
        let pages = doc.get_object_mut(pages_id).unwrap().as_dict_mut().unwrap();
        pages.set("Kids", vec![Object::Reference(page_id)]);
        pages.set("Count", 1);
        let catalog_id = doc.add_object(
            dictionary! { "Type" => "Catalog", "Pages" => Object::Reference(pages_id) },
        );
        doc.trailer.set("Root", Object::Reference(catalog_id));
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    fn scan_fixture() -> (Vec<u8>, u32, u32, String) {
        // Crisp 5x7 bitmap glyphs scaled 12x, drawn directly into RGBA pixels.
        const TEXT: &str = "HELLOWORLD";
        fn glyph(c: char) -> [u8; 7] {
            match c {
                'A' => [14, 17, 17, 31, 17, 17, 17],
                'C' => [14, 17, 16, 16, 16, 17, 14],
                'D' => [30, 17, 17, 17, 17, 17, 30],
                'H' => [17, 17, 17, 31, 17, 17, 17],
                'E' => [31, 16, 16, 30, 16, 16, 31],
                'F' => [31, 16, 16, 30, 16, 16, 16],
                'I' => [31, 4, 4, 4, 4, 4, 31],
                'K' => [17, 18, 20, 24, 20, 18, 17],
                'L' => [16, 16, 16, 16, 16, 16, 31],
                'N' => [17, 25, 25, 21, 19, 19, 17],
                'O' => [14, 17, 17, 17, 17, 17, 14],
                'R' => [30, 17, 17, 30, 20, 18, 17],
                'S' => [15, 16, 16, 14, 1, 1, 30],
                'W' => [17, 17, 17, 21, 21, 21, 10],
                _ => [0; 7],
            }
        }
        let scale = 18u32;
        let width = 1600u32;
        let height = 400u32;
        let mut rgba = vec![255; (width * height * 4) as usize];
        for (idx, ch) in TEXT.chars().enumerate() {
            let x0 = 80 + idx as u32 * 130;
            for (y, row) in glyph(ch).iter().enumerate() {
                for x in 0..5 {
                    if row & (1 << (4 - x)) != 0 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let p =
                                    (((80 + y as u32 * scale + dy) * width + x0 + x * scale + dx)
                                        * 4) as usize;
                                rgba[p..p + 4].copy_from_slice(&[0, 0, 0, 255]);
                            }
                        }
                    }
                }
            }
        }
        (rgba, width, height, TEXT.into())
    }

    fn image_only_pdf(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.add_object(
            dictionary! {"Type" => "Pages", "Kids" => Vec::<Object>::new(), "Count" => 0},
        );
        let (pixels, _) = rgba.as_chunks::<4>();
        let rgb: Vec<u8> = pixels.iter().flat_map(|p| p[..3].iter().copied()).collect();
        let image_id = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => width as i64,
                "Height" => height as i64, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8
            },
            rgb,
        ));
        let content_id = doc.add_object(Stream::new(
            lopdf::Dictionary::new(),
            b"q 300 0 0 75 0 0 cm /Im0 Do Q".to_vec(),
        ));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => Object::Reference(pages_id),
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 75.into()],
            "Resources" => dictionary! {"XObject" => dictionary! {"Im0" => Object::Reference(image_id)}},
            "Contents" => Object::Reference(content_id),
        });
        let pages = doc.get_object_mut(pages_id).unwrap().as_dict_mut().unwrap();
        pages.set("Kids", vec![Object::Reference(page_id)]);
        pages.set("Count", 1);
        let catalog = doc
            .add_object(dictionary! {"Type" => "Catalog", "Pages" => Object::Reference(pages_id)});
        doc.trailer.set("Root", Object::Reference(catalog));
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn ocr_real_models_recognize_unseen_scanned_pdf() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ocr-models");
        let detection = root.join("text-detection.rten");
        let recognition = root.join("text-recognition.rten");
        if !detection.is_file() || !recognition.is_file() {
            eprintln!(
                "skipping real OCR inference: official model files are absent from {}",
                root.display()
            );
            return;
        }
        let status = validate_rten_model_pair(
            &detection,
            &recognition,
            OCR_DETECTION_MODEL_SHA256,
            OCR_RECOGNITION_MODEL_SHA256,
        );
        assert!(
            status.pair_integrity_matches,
            "official OCR model checksum validation failed: {status:?}"
        );
        assert_eq!(status.detection.byte_size, Some(OCR_DETECTION_MODEL_SIZE));
        assert_eq!(
            status.recognition.byte_size,
            Some(OCR_RECOGNITION_MODEL_SIZE)
        );
        let (rgba, width, height, ground_truth) = scan_fixture();
        let source = image_only_pdf(&rgba, width, height);
        let source_doc = Document::load_mem(&source).unwrap();
        assert!(
            source_doc.extract_text(&[1]).unwrap().trim().is_empty(),
            "source scan unexpectedly contains PDF text"
        );
        let runtime = OcrRuntime::load(&detection, &recognition)
            .expect("OcrRuntime::load should accept official RTEN models");
        let (searchable, page) = runtime
            .ocr_rgba_into_pdf(&source, 0, &rgba, width, height, &AtomicBool::new(false))
            .expect("real OCR inference should succeed");
        let out = fixture_dir("real-inference").join("searchable.pdf");
        std::fs::write(&out, searchable).unwrap();
        let reloaded = Document::load(&out).unwrap();
        let recognized = reloaded.extract_text(&[1]).unwrap();
        assert!(
            !recognized.trim().is_empty(),
            "real OCR returned no searchable text; words={:?}",
            page.words
        );
        let (cer, wer) = compute_cer_wer(&ground_truth, recognized.trim());
        println!(
            "real OCR recognized: {:?}; ground truth: {:?}; CER={cer:.6}; WER={wer:.6}",
            recognized.trim(),
            ground_truth
        );
    }

    #[test]
    fn discovers_only_present_conventional_model_files() {
        let dir =
            std::env::temp_dir().join(format!("rustbat-ocr-discovery-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let detection = dir.join("text-detection.rten");
        let recognition = dir.join("text-recognition.rten");
        assert_eq!(discover_local_models(&dir), (None, None));
        std::fs::write(&detection, b"model").unwrap();
        assert_eq!(discover_local_models(&dir), (Some(detection.clone()), None));
        std::fs::write(&recognition, b"model").unwrap();
        assert_eq!(
            discover_local_models(&dir),
            (Some(detection), Some(recognition))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn embeds_text_layer_and_survives_save_reload_extraction() {
        let original = one_page_pdf();
        let output = embed_text_layer_into_pdf(
            &original,
            0,
            b"BT\n3 Tr\n/F1 12 Tf\n1 0 0 1 20 30 Tm\n(Embedded words) Tj\nET\n",
        )
        .unwrap();
        let reloaded = Document::load_mem(&output).unwrap();
        let extracted = reloaded.extract_text(&[1]).unwrap();
        assert!(extracted.contains("Existing"));
        assert!(extracted.contains("Embedded words"));
        let page_id = *reloaded.get_pages().values().next().unwrap();
        let page = reloaded.get_object(page_id).unwrap().as_dict().unwrap();
        assert!(page.get(b"Annots").is_ok());
        assert!(
            page.get(b"Resources")
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"Font")
                .is_ok()
        );
    }

    #[test]
    fn searchable_layer_preserves_spaces_between_words_after_save_reload() {
        let boxes = [
            RecognizedWordBox {
                text: "clear".into(),
                x: 10.0,
                y: 30.0,
                width: 20.0,
                height: 12.0,
            },
            RecognizedWordBox {
                text: "printed".into(),
                x: 35.0,
                y: 30.0,
                width: 30.0,
                height: 12.0,
            },
            RecognizedWordBox {
                text: "documents".into(),
                x: 70.0,
                y: 30.0,
                width: 40.0,
                height: 12.0,
            },
        ];
        let layer = build_searchable_text_layer(300.0, 200.0, &boxes).unwrap();
        let output =
            embed_text_layer_into_pdf(one_page_pdf().as_slice(), 0, layer.as_bytes()).unwrap();
        let reloaded = Document::load_mem(&output).unwrap();
        let extracted = reloaded.extract_text(&[1]).unwrap();
        assert!(
            extracted.contains("clear printed documents"),
            "{extracted:?}"
        );
    }

    #[test]
    fn embedding_does_not_overwrite_existing_f1_font_resource() {
        let mut document = Document::load_mem(&one_page_pdf()).unwrap();
        let original_font_id = document.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier"
        });
        let page_id = *document.get_pages().values().next().unwrap();
        let page = document
            .get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap();
        page.set(
            "Resources",
            dictionary! {
                "Font" => dictionary! { "F1" => Object::Reference(original_font_id) }
            },
        );
        let mut source = Vec::new();
        document.save_to(&mut source).unwrap();

        let output = embed_text_layer_into_pdf(&source, 0, b"BT /F1 12 Tf (New) Tj ET").unwrap();
        let reloaded = Document::load_mem(&output).unwrap();
        let page_id = *reloaded.get_pages().values().next().unwrap();
        let page = reloaded.get_object(page_id).unwrap().as_dict().unwrap();
        let resources = page.get(b"Resources").unwrap().as_dict().unwrap();
        let fonts = resources.get(b"Font").unwrap().as_dict().unwrap();
        assert_eq!(
            fonts.get(b"F1").unwrap(),
            &Object::Reference(original_font_id)
        );
        assert!(fonts.has(b"RBOcrF1"));
    }

    #[test]
    fn error_rates_measure_edits_and_allow_rates_over_one() {
        assert_eq!(compute_cer_wer("cat dog", "cat bog"), (1.0 / 7.0, 0.5));
        assert_eq!(compute_cer_wer("", "extra words"), (11.0, 2.0));
        assert_eq!(compute_cer_wer("same", "same"), (0.0, 0.0));
    }

    #[test]
    fn deskew_estimate_is_bounded_and_handles_invalid_images() {
        assert_eq!(deskew_angle_deg(&[], 0, 0), 0.0);
        assert_eq!(deskew_angle_deg(&[0, 0], 2, 2), 0.0);
        let pixels = vec![255; 80 * 40];
        assert_eq!(deskew_angle_deg(&pixels, 80, 40), 0.0);

        let (w, h) = (120, 60);
        let mut tilted = vec![255; w * h];
        for x in 0..w {
            let y = (30.0 + (x as f32 - 60.0) * 3.0_f32.to_radians().tan()).round() as usize;
            tilted[y * w + x] = 0;
        }
        assert!((deskew_angle_deg(&tilted, w, h) + 3.0).abs() <= 0.25);
    }

    #[test]
    fn reports_missing_model_honestly() {
        let dir = std::env::temp_dir().join("rustbat-ocr-missing-models");
        assert_eq!(
            check_model_status(&dir, OcrLanguage::English),
            ModelStatus::NotInstalled
        );
    }

    #[test]
    fn runtime_reports_missing_and_invalid_models_honestly() {
        let dir =
            std::env::temp_dir().join(format!("rustbat-ocr-model-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let missing = OcrRuntime::load(
            &dir.join("missing-detect.rten"),
            &dir.join("missing-rec.rten"),
        );
        assert!(matches!(missing, Err(OcrError::ModelNotInstalled(_))));
        let bad_detection = dir.join("bad-detect.rten");
        let bad_recognition = dir.join("bad-rec.rten");
        std::fs::write(&bad_detection, b"not an RTEN model").unwrap();
        std::fs::write(&bad_recognition, b"not an RTEN model").unwrap();
        assert!(matches!(
            OcrRuntime::load(&bad_detection, &bad_recognition),
            Err(OcrError::Runtime(_))
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn runtime_rejects_empty_dimensions_and_bad_rgba_lengths_before_inference() {
        assert!(matches!(
            validate_rgba(&[], 0, 0),
            Err(OcrError::Runtime(_))
        ));
        assert!(matches!(
            validate_rgba(&[], 1, 1),
            Err(OcrError::Runtime(_))
        ));
        assert!(validate_rgba(&[0; 4], 1, 1).is_ok());
    }

    #[test]
    fn cancelled_flag_is_observed_before_input_validation() {
        let cancelled = AtomicBool::new(true);
        assert!(matches!(check_cancel(&cancelled), Err(OcrError::Cancelled)));
    }

    #[test]
    fn catalog_reports_missing_and_layer_is_invisible_text() {
        let dir = std::env::temp_dir().join("rustbat-ocr-no-models");
        assert!(list_installed_models(&dir).iter().all(|m| !m.installed));
        let layer = build_searchable_text_layer(
            612.0,
            792.0,
            &[RecognizedWordBox {
                text: "A (word)".into(),
                x: 10.0,
                y: 20.0,
                width: 40.0,
                height: 12.0,
            }],
        )
        .unwrap();
        assert!(layer.starts_with("BT\n3 Tr\n"));
        assert!(layer.contains("(A \\(word\\) ) Tj"));
        assert!(layer.ends_with("ET\n"));
    }

    #[test]
    fn otsu_threshold_returns_binary_rgba_grayscale_pixels() {
        let (pixels, threshold) = preprocess_rgba_grayscale_otsu(
            &[
                0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255,
            ],
            4,
            1,
        )
        .unwrap();
        assert_eq!(threshold, 0);
        assert_eq!(pixels, vec![0, 0, 255, 255]);
        assert!(preprocess_rgba_grayscale_otsu(&[], 0, 0).is_err());
    }

    #[test]
    fn ocr_preprocessing_normalizes_contrast_and_returns_opaque_gray_rgba() {
        let input = [20, 10, 0, 0, 120, 110, 100, 0, 220, 210, 200, 0];
        let output = preprocess_for_ocr_rgba(&input, 3, 1, false).unwrap();
        assert_eq!(
            output,
            [0, 0, 0, 255, 128, 128, 128, 255, 255, 255, 255, 255]
        );
    }

    #[test]
    fn ocr_preprocessing_handles_flat_and_empty_images_without_panicking() {
        assert!(preprocess_for_ocr_rgba(&[], 0, 0, true).is_err());
        assert!(preprocess_for_ocr_rgba(&[], 1, 1, false).is_err());
        assert_eq!(
            preprocess_for_ocr_rgba(&[42, 42, 42, 3], 1, 1, true).unwrap(),
            [42, 42, 42, 255]
        );
    }

    #[test]
    fn sequential_page_pipeline_cancels_before_page_two() {
        let cancel = AtomicBool::new(false);
        let mut visited = Vec::new();
        let result = run_pages_sequentially(
            3,
            &cancel,
            |page| {
                visited.push(page);
                Ok(page)
            },
            |done, _| {
                if done == 1 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        assert!(matches!(result, Err(OcrError::Cancelled)));
        assert_eq!(visited, [0]);
    }

    #[test]
    fn checksum_verification_matches_known_sha256() {
        let path = std::env::temp_dir().join("rustbat-ocr-checksum-fixture");
        std::fs::write(&path, b"abc").unwrap();
        assert!(
            verify_model_checksum(
                &path,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            )
            .unwrap()
        );
        assert!(!verify_model_checksum(&path, "00").unwrap());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn validates_and_imports_model_pair_with_real_hashes() {
        let root = fixture_dir("pair-import");
        let src = root.join("source");
        let dest = root.join("installed");
        std::fs::create_dir_all(&src).unwrap();
        let det = src.join("text-detection.rten");
        let rec = src.join("text-recognition.rten");
        let det_bytes = b"detection fixture weights";
        let rec_bytes = b"recognition fixture weights";
        std::fs::write(&det, det_bytes).unwrap();
        std::fs::write(&rec, rec_bytes).unwrap();
        let det_hash = sha256_hex(det_bytes);
        let rec_hash = sha256_hex(rec_bytes);

        let status = validate_rten_model_pair(&det, &rec, &det_hash, &rec_hash);
        assert!(status.pair_integrity_matches);
        assert_eq!(status.detection.byte_size, Some(det_bytes.len() as u64));
        assert_eq!(status.detection.sha256.as_deref(), Some(det_hash.as_str()));
        assert_eq!(status.recognition.byte_size, Some(rec_bytes.len() as u64));

        let imported = import_model_pair_to_dir(&det, &rec, &dest, &det_hash, &rec_hash).unwrap();
        assert!(imported.pair_integrity_matches);
        assert_eq!(
            std::fs::read(dest.join("text-detection.rten")).unwrap(),
            det_bytes
        );
        assert_eq!(
            std::fs::read(dest.join("text-recognition.rten")).unwrap(),
            rec_bytes
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn model_pair_status_and_import_report_missing_file() {
        let root = fixture_dir("pair-missing");
        let det = root.join("text-detection.rten");
        let rec = root.join("text-recognition.rten");
        std::fs::write(&det, b"detection").unwrap();
        let status = validate_rten_model_pair(&det, &rec, &sha256_hex(b"detection"), "00");
        assert!(status.detection.exists);
        assert!(!status.recognition.exists);
        assert_eq!(status.recognition.byte_size, None);
        assert_eq!(status.recognition.sha256, None);
        assert!(!status.pair_integrity_matches);
        assert!(
            import_model_pair_to_dir(
                &det,
                &rec,
                &root.join("installed"),
                &sha256_hex(b"detection"),
                "00"
            )
            .is_err()
        );
        assert!(!root.join("installed").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn checksum_mismatch_leaves_no_staged_or_installed_files() {
        let root = fixture_dir("pair-mismatch");
        let det = root.join("text-detection.rten");
        let rec = root.join("text-recognition.rten");
        std::fs::write(&det, b"detection").unwrap();
        std::fs::write(&rec, b"recognition").unwrap();
        let dest = root.join("installed");
        assert!(
            import_model_pair_to_dir(
                &det,
                &rec,
                &dest,
                &sha256_hex(b"wrong detection"),
                &sha256_hex(b"recognition"),
            )
            .is_err()
        );
        if dest.exists() {
            assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
