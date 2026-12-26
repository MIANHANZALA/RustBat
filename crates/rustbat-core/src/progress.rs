use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Cloneable cooperative cancellation handle for background work.
#[derive(Clone, Debug, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub fn check(&self) -> crate::Result<()> {
        if self.is_cancelled() {
            Err(crate::Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// A truthful progress snapshot. `total = None` means the total is unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub completed: u64,
    pub total: Option<u64>,
    pub message: Option<String>,
}

impl Progress {
    pub fn new(completed: u64, total: Option<u64>, message: Option<String>) -> crate::Result<Self> {
        if total.is_some_and(|n| completed > n) {
            return Err(crate::Error::InvalidInput(
                "completed progress exceeds total".into(),
            ));
        }
        Ok(Self {
            completed,
            total,
            message,
        })
    }
    pub fn fraction(&self) -> Option<f64> {
        self.total.map(|n| {
            if n == 0 {
                1.0
            } else {
                self.completed as f64 / n as f64
            }
        })
    }
}
