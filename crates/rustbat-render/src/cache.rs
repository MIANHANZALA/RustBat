//! LRU page cache bounded by both entry count and memory byte budget.

use std::num::NonZeroUsize;
use std::sync::Arc;

use lru::LruCache;

use crate::types::{RenderKey, RenderedPage};

/// Bounded LRU cache preventing unbounded decoded-page memory growth.
pub struct BoundedRenderCache {
    cache: LruCache<RenderKey, Arc<RenderedPage>>,
    max_bytes: usize,
    current_bytes: usize,
}

impl BoundedRenderCache {
    /// Create a cache capped at `max_entries` items and `max_bytes` total RGBA bytes.
    #[must_use]
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let cap = NonZeroUsize::new(max_entries.max(1)).unwrap();
        Self {
            cache: LruCache::new(cap),
            max_bytes,
            current_bytes: 0,
        }
    }

    /// Look up a cached bitmap, marking it most-recently-used.
    pub fn get(&mut self, key: &RenderKey) -> Option<Arc<RenderedPage>> {
        self.cache.get(key).cloned()
    }

    /// Insert a bitmap, evicting least-recently-used entries until within budget.
    pub fn insert(&mut self, key: RenderKey, page: Arc<RenderedPage>) {
        let incoming = page.byte_len();
        if let Some(prev) = self.cache.pop(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(prev.byte_len());
        }
        if incoming > self.max_bytes {
            return;
        }
        while self.current_bytes.saturating_add(incoming) > self.max_bytes {
            let Some((_k, evicted)) = self.cache.pop_lru() else {
                break;
            };
            self.current_bytes = self.current_bytes.saturating_sub(evicted.byte_len());
        }
        if let Some((_ev_key, evicted)) = self.cache.push(key, page) {
            self.current_bytes = self.current_bytes.saturating_sub(evicted.byte_len());
        }
        self.current_bytes = self.current_bytes.saturating_add(incoming);
    }

    /// Current total cached RGBA bytes.
    #[must_use]
    pub fn current_bytes(&self) -> usize {
        self.current_bytes
    }

    /// Current number of cached entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    /// Whether the cache has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// Remove all entries from the cache.
    pub fn clear(&mut self) {
        self.cache.clear();
        self.current_bytes = 0;
    }
}
