//! Render cache keys and rasterized bitmap types.

/// Cache key identifying a rendered page variant.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct RenderKey {
    pub doc_id: u64,
    pub page_index: usize,
    pub scale_milli: u32,
    pub rotation_deg: u16,
}

impl RenderKey {
    /// Construct a key from a floating-point zoom scale.
    #[must_use]
    pub fn new(doc_id: u64, page_index: usize, scale: f32, rotation_deg: u16) -> Self {
        let scale_milli = (scale.max(0.05) * 1000.0).round() as u32;
        Self {
            doc_id,
            page_index,
            scale_milli,
            rotation_deg: rotation_deg % 360,
        }
    }
}

/// Straight-alpha RGBA bitmap produced by the PDF rasterizer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedPage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RenderedPage {
    /// Approximate memory footprint in bytes.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }
}
