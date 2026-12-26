//! Lazy PDF page rasterization and bounded LRU caching.

pub mod async_pool;
pub mod cache;
pub mod engine;
pub mod error;
pub mod types;

pub use async_pool::{AsyncRenderPool, RenderRequest, RenderResponse};
pub use cache::BoundedRenderCache;
pub use engine::{MAX_RENDER_DIMENSION, PdfRenderer};
pub use error::{RenderError, Result};
pub use types::{RenderKey, RenderedPage};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn cache_evicts_by_byte_budget() {
        let mut cache = BoundedRenderCache::new(10, 100);
        let mk = |idx| {
            let p = Arc::new(RenderedPage {
                width: 4,
                height: 3,
                rgba: vec![255; 48],
            });
            (RenderKey::new(1, idx, 1.0, 0), p)
        };
        let (k0, p0) = mk(0);
        let (k1, p1) = mk(1);
        let (k2, p2) = mk(2);
        cache.insert(k0, p0);
        cache.insert(k1, p1);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.current_bytes(), 96);
        cache.insert(k2, p2);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&k0).is_none());
        assert!(cache.get(&k1).is_some());
        assert!(cache.get(&k2).is_some());
    }

    #[test]
    fn rejects_cancelled_render() {
        let cancel = AtomicBool::new(true);
        let res = PdfRenderer::render_page(Arc::new(Vec::new()), 0, 1.0, &cancel);
        assert!(matches!(res, Err(RenderError::Cancelled)));
    }
}
