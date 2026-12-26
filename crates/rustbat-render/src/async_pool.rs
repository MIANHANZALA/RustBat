//! Bounded asynchronous page rendering with priority scheduling and cancellation.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use crate::{BoundedRenderCache, PdfRenderer, RenderError, RenderKey, RenderedPage};

/// A page render to schedule. Higher priority values run first.
#[derive(Clone, Debug)]
pub struct RenderRequest {
    pub doc_id: u64,
    pub generation: u64,
    pub page_index: usize,
    pub scale: f32,
    pub priority: u8,
    pub pdf_bytes: Arc<Vec<u8>>,
}

/// Result of a scheduled render.
#[derive(Debug)]
pub struct RenderResponse {
    pub doc_id: u64,
    pub generation: u64,
    pub page_index: usize,
    pub scale: f32,
    pub result: crate::Result<RenderedPage>,
}

struct Queued {
    request: RenderRequest,
    cancel: Arc<AtomicBool>,
    doc_cancel: Arc<AtomicBool>,
    reply: mpsc::Sender<RenderResponse>,
    sequence: u64,
}

struct State {
    queue: VecDeque<Queued>,
    generations: HashMap<u64, u64>,
    doc_cancel: HashMap<u64, Arc<AtomicBool>>,
    next_sequence: u64,
    shutdown: bool,
    cache: BoundedRenderCache,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

/// Fixed-size rendering pool with a bounded, priority ordered work queue.
pub struct AsyncRenderPool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    capacity: usize,
}

impl AsyncRenderPool {
    /// Start `worker_count` workers and configure queue and cache limits.
    #[must_use]
    pub fn new(
        worker_count: usize,
        queue_capacity: usize,
        cache_entries: usize,
        cache_bytes: usize,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                generations: HashMap::new(),
                doc_cancel: HashMap::new(),
                next_sequence: 0,
                shutdown: false,
                cache: BoundedRenderCache::new(cache_entries, cache_bytes),
            }),
            ready: Condvar::new(),
        });
        let mut workers = Vec::new();
        for idx in 0..worker_count.max(1) {
            let worker_shared = Arc::clone(&shared);
            if let Ok(handle) = thread::Builder::new()
                .name(format!("rustbat-render-{idx}"))
                .spawn(move || worker(worker_shared))
            {
                workers.push(handle);
            }
        }
        Self {
            shared,
            workers,
            capacity: queue_capacity.max(1),
        }
    }

    /// Enqueue a request. At capacity, the lowest-priority oldest request is evicted.
    /// Its receiver gets a cancellation response. The returned receiver yields the result.
    pub fn submit(&self, request: RenderRequest) -> mpsc::Receiver<RenderResponse> {
        let (tx, rx) = mpsc::channel();
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let generation = *state
            .generations
            .entry(request.doc_id)
            .or_insert(request.generation);
        if generation != request.generation || state.shutdown {
            let _ = tx.send(response(&request, Err(RenderError::Cancelled)));
            return rx;
        }
        if state
            .doc_cancel
            .get(&request.doc_id)
            .is_some_and(|v| v.load(Ordering::Acquire))
        {
            let fresh = Arc::new(AtomicBool::new(false));
            state.doc_cancel.insert(request.doc_id, Arc::clone(&fresh));
        }
        let doc_cancel = Arc::clone(
            state
                .doc_cancel
                .entry(request.doc_id)
                .or_insert_with(|| Arc::new(AtomicBool::new(false))),
        );
        let cancel = Arc::new(AtomicBool::new(false));
        let key = RenderKey::new(request.doc_id, request.page_index, request.scale, 0);
        if let Some(page) = state.cache.get(&key) {
            let _ = tx.send(response(&request, Ok((*page).clone())));
            return rx;
        }
        if state.queue.len() >= self.capacity {
            let index = state
                .queue
                .iter()
                .enumerate()
                .min_by_key(|(_, q)| (q.request.priority, q.sequence))
                .map(|(i, _)| i)
                .unwrap();
            if request.priority > state.queue[index].request.priority {
                let evicted = state.queue.remove(index).unwrap();
                evicted.cancel.store(true, Ordering::Release);
                let _ = evicted
                    .reply
                    .send(response(&evicted.request, Err(RenderError::Cancelled)));
            } else {
                let _ = tx.send(response(&request, Err(RenderError::Cancelled)));
                return rx;
            }
        }
        let sequence = state.next_sequence;
        state.next_sequence = state.next_sequence.wrapping_add(1);
        state.queue.push_back(Queued {
            request,
            cancel,
            doc_cancel,
            reply: tx,
            sequence,
        });
        self.shared.ready.notify_one();
        rx
    }

    /// Submit a visible page at the highest scheduling priority.
    pub fn submit_visible(&self, mut request: RenderRequest) -> mpsc::Receiver<RenderResponse> {
        request.priority = u8::MAX;
        self.submit(request)
    }

    /// Queue the pages immediately before and after a visible page as low-priority work.
    pub fn prefetch_adjacent(
        &self,
        request: &RenderRequest,
    ) -> Vec<mpsc::Receiver<RenderResponse>> {
        [-1_isize, 1]
            .into_iter()
            .filter_map(|offset| {
                let index = request.page_index.checked_add_signed(offset)?;
                let mut adjacent = request.clone();
                adjacent.page_index = index;
                adjacent.priority = request.priority.saturating_sub(1);
                Some(self.submit(adjacent))
            })
            .collect()
    }

    /// Set the current document generation and immediately cancel its obsolete work.
    pub fn invalidate_generation(&self, doc_id: u64, generation: u64) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.generations.insert(doc_id, generation);
        if let Some(token) = state.doc_cancel.get(&doc_id) {
            token.store(true, Ordering::Release);
        }
        state
            .doc_cancel
            .insert(doc_id, Arc::new(AtomicBool::new(false)));
        for queued in state
            .queue
            .iter()
            .filter(|q| q.request.doc_id == doc_id && q.request.generation != generation)
        {
            queued.cancel.store(true, Ordering::Release);
            let _ = queued
                .reply
                .send(response(&queued.request, Err(RenderError::Cancelled)));
        }
        state
            .queue
            .retain(|q| q.request.doc_id != doc_id || q.request.generation == generation);
        self.shared.ready.notify_all();
    }

    /// Cancel all active and queued work for a document.
    pub fn cancel_doc(&self, doc_id: u64) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let token = state
            .doc_cancel
            .entry(doc_id)
            .or_insert_with(|| Arc::new(AtomicBool::new(false)));
        token.store(true, Ordering::Release);
        for queued in state.queue.iter().filter(|q| q.request.doc_id == doc_id) {
            queued.cancel.store(true, Ordering::Release);
            let _ = queued
                .reply
                .send(response(&queued.request, Err(RenderError::Cancelled)));
        }
        state.queue.retain(|q| q.request.doc_id != doc_id);
        self.shared.ready.notify_all();
    }

    /// Read a cached page, updating its LRU position.
    pub fn cached(&self, key: &RenderKey) -> Option<Arc<RenderedPage>> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cache
            .get(key)
    }
}

impl Drop for AsyncRenderPool {
    fn drop(&mut self) {
        {
            let mut state = self
                .shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.shutdown = true;
            for queued in state.queue.drain(..) {
                queued.cancel.store(true, Ordering::Release);
                let _ = queued
                    .reply
                    .send(response(&queued.request, Err(RenderError::Cancelled)));
            }
        }
        self.shared.ready.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn response(request: &RenderRequest, result: crate::Result<RenderedPage>) -> RenderResponse {
    RenderResponse {
        doc_id: request.doc_id,
        generation: request.generation,
        page_index: request.page_index,
        scale: request.scale,
        result,
    }
}

fn worker(shared: Arc<Shared>) {
    loop {
        let queued = {
            let mut state = shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            loop {
                if state.shutdown {
                    return;
                }
                if let Some((index, _)) = state
                    .queue
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, q)| (q.request.priority, std::cmp::Reverse(q.sequence)))
                {
                    break state.queue.remove(index).unwrap();
                }
                state = shared
                    .ready
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        };
        let q = queued;
        let response = {
            let state = shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let generation = state
                .generations
                .get(&q.request.doc_id)
                .copied()
                .unwrap_or(q.request.generation);
            let cancelled = q.doc_cancel.load(Ordering::Acquire);
            if generation != q.request.generation || cancelled || q.cancel.load(Ordering::Acquire) {
                response(&q.request, Err(RenderError::Cancelled))
            } else {
                drop(state);
                let result = PdfRenderer::render_page(
                    Arc::clone(&q.request.pdf_bytes),
                    q.request.page_index,
                    q.request.scale,
                    &q.cancel,
                );
                let mut state = shared
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let still_current = state
                    .generations
                    .get(&q.request.doc_id)
                    .copied()
                    .unwrap_or(q.request.generation)
                    == q.request.generation
                    && !q.doc_cancel.load(Ordering::Acquire)
                    && !q.cancel.load(Ordering::Acquire);
                if still_current {
                    if let Ok(page) = &result {
                        state.cache.insert(
                            RenderKey::new(
                                q.request.doc_id,
                                q.request.page_index,
                                q.request.scale,
                                0,
                            ),
                            Arc::new(page.clone()),
                        );
                    }
                    response(&q.request, result)
                } else {
                    response(&q.request, Err(RenderError::Cancelled))
                }
            }
        };
        let _ = q.reply.send(response);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(page_index: usize, generation: u64) -> RenderRequest {
        RenderRequest {
            doc_id: 42,
            generation,
            page_index,
            scale: 0.5,
            priority: 1,
            pdf_bytes: Arc::new(Vec::new()),
        }
    }

    fn one_page_pdf() -> Arc<Vec<u8>> {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for object in [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 32 32] /Resources << >> /Contents 4 0 R >>\nendobj\n",
            "4 0 obj\n<< /Length 0 >>\nstream\n\nendstream\nendobj\n",
        ] {
            offsets.push(bytes.len());
            bytes.extend_from_slice(object.as_bytes());
        }
        let xref = bytes.len();
        bytes.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        Arc::new(bytes)
    }

    #[test]
    fn generation_invalidation_and_stale_requests_are_discarded() {
        let pool = AsyncRenderPool::new(1, 2, 8, 1024);
        pool.invalidate_generation(42, 3);
        assert!(matches!(
            pool.submit(request(0, 2)).recv().unwrap().result,
            Err(RenderError::Cancelled)
        ));
        pool.invalidate_generation(42, 4);
    }

    #[test]
    fn cancellation_discards_queued_work() {
        let pool = AsyncRenderPool::new(1, 2, 8, 1024);
        let rx = pool.submit(request(0, 0));
        pool.cancel_doc(42);
        assert!(matches!(
            rx.recv().unwrap().result,
            Err(RenderError::Cancelled) | Err(RenderError::Pdf(_))
        ));
    }

    #[test]
    fn cache_hit_and_concurrent_multi_page_rendering() {
        let pool = AsyncRenderPool::new(3, 8, 8, 1024);
        let mut req = request(0, 0);
        req.pdf_bytes = one_page_pdf();
        let receivers: Vec<_> = (0..4)
            .map(|i| {
                let mut r = req.clone();
                r.page_index = i;
                pool.submit(r)
            })
            .collect();
        for (i, rx) in receivers.into_iter().enumerate() {
            let result = rx.recv().unwrap().result;
            if i == 0 {
                assert!(result.is_ok());
            } else {
                assert!(matches!(result, Err(RenderError::InvalidPage { .. })));
            }
        }
        let cached_request = req.clone();
        assert!(pool.submit(cached_request).recv().unwrap().result.is_ok());
        let key = RenderKey::new(42, 0, 0.5, 0);
        assert!(pool.cached(&key).is_some());
    }
}
