//! Pure-Rust PDF rasterization engine backed by `hayro 0.10.0`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

use crate::error::{RenderError, Result};
use crate::types::RenderedPage;

/// Maximum pixel dimension allowed per rendered axis to prevent OOM DoS.
pub const MAX_RENDER_DIMENSION: u32 = 8192;

/// Stateless rasterization helper operating on shared PDF byte buffers.
pub struct PdfRenderer;

impl PdfRenderer {
    /// Rasterize a single 0-based page at `scale` (1.0 = 72 DPI).
    pub fn render_page(
        pdf_bytes: Arc<Vec<u8>>,
        page_index: usize,
        scale: f32,
        cancel: &AtomicBool,
    ) -> Result<RenderedPage> {
        if cancel.load(Ordering::Relaxed) {
            return Err(RenderError::Cancelled);
        }
        let pdf = Pdf::new(pdf_bytes).map_err(|e| RenderError::Pdf(format!("{e:?}")))?;
        let pages = pdf.pages();
        let count = pages.len();
        let page = pages.get(page_index).ok_or(RenderError::InvalidPage {
            index: page_index,
            count,
        })?;

        let (base_w, base_h) = page.render_dimensions();
        let clamped_scale = scale.clamp(0.05, 8.0);
        let out_w = (base_w * clamped_scale).round().max(1.0) as u32;
        let out_h = (base_h * clamped_scale).round().max(1.0) as u32;
        if out_w > MAX_RENDER_DIMENSION || out_h > MAX_RENDER_DIMENSION {
            return Err(RenderError::ResourceLimit {
                width: out_w,
                height: out_h,
                max: MAX_RENDER_DIMENSION,
            });
        }

        if cancel.load(Ordering::Relaxed) {
            return Err(RenderError::Cancelled);
        }

        let cache = RenderCache::new();
        let interp = InterpreterSettings::default();
        let render_settings = RenderSettings::default();
        let pixmap_settings = PixmapSettings {
            x_scale: clamped_scale,
            y_scale: clamped_scale,
            bg_color: WHITE,
        };
        let pixmap = render(page, &cache, &interp, &render_settings, &pixmap_settings);
        let rgba = pixmap.data_as_u8_slice().to_vec();
        Ok(RenderedPage {
            width: u32::from(pixmap.width()),
            height: u32::from(pixmap.height()),
            rgba,
        })
    }

    /// Rasterize a thumbnail bounded to `max_width_px`.
    pub fn render_thumbnail(
        pdf_bytes: Arc<Vec<u8>>,
        page_index: usize,
        max_width_px: u32,
        cancel: &AtomicBool,
    ) -> Result<RenderedPage> {
        let pdf =
            Pdf::new(Arc::clone(&pdf_bytes)).map_err(|e| RenderError::Pdf(format!("{e:?}")))?;
        let pages = pdf.pages();
        let count = pages.len();
        let page = pages.get(page_index).ok_or(RenderError::InvalidPage {
            index: page_index,
            count,
        })?;
        let (base_w, _base_h) = page.render_dimensions();
        let scale = (max_width_px.max(16) as f32 / base_w.max(1.0)).clamp(0.05, 4.0);
        Self::render_page(pdf_bytes, page_index, scale, cancel)
    }
}
