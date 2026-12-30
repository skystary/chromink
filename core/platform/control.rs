use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
pub const BUDGET: &str = "图像内存或轮廓复杂度超过当前预算，请减少颜色、缩小图片或增加斑点过滤";
pub const CANCELLED: &str = "操作已取消";
/// One allocation shared by a request, its worker and its reservations.
#[derive(Clone)]
pub struct WorkControl(Arc<State>);

struct State {
    cancel: AtomicBool,
    failed: AtomicBool,
    used: AtomicUsize,
    limit: usize,
}

impl WorkControl {
    pub fn new(limit: usize) -> Self {
        Self(Arc::new(State {
            cancel: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            used: AtomicUsize::new(0),
            limit,
        }))
    }

    pub fn unlimited() -> Self {
        Self::new(usize::MAX)
    }

    pub fn cancelled(&self) -> bool {
        self.0.cancel.load(Ordering::Relaxed) || self.0.failed.load(Ordering::Relaxed)
    }
    pub fn check(&self) -> Result<(), String> {
        if self.0.failed.load(Ordering::Relaxed) {
            Err(BUDGET.into())
        } else if self.cancelled() {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }
    pub fn cancel(&self) {
        self.0.cancel.store(true, Ordering::Relaxed);
    }
    pub fn claim(&self, bytes: usize) -> Result<(), String> {
        self.check()?;
        let result = self
            .0
            .used
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes)
                    .filter(|total| *total <= self.0.limit)
            });
        result.map(|_| ()).map_err(|_| {
            self.0.failed.store(true, Ordering::Relaxed);
            BUDGET.into()
        })
    }
    pub fn remaining(&self) -> usize {
        self.0
            .limit
            .saturating_sub(self.0.used.load(Ordering::Relaxed))
    }
    pub fn reserve(&self, bytes: usize) -> Result<Reservation, String> {
        self.claim(bytes)?;
        Ok(Reservation {
            control: self.clone(),
            bytes,
        })
    }
}
pub struct Reservation {
    control: WorkControl,
    bytes: usize,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        self.control.0.used.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}
pub use crate::limits::validate_decode;

/// The decode and algorithm budget: a third of the memory the OS reports as
/// available, clamped to 16 MB–2 GB (512 MB when unknown). Measured on every
/// call and handed to the codecs, which have no view of the system.
pub fn memory_budget() -> usize {
    let budget = crate::limits::available_memory()
        .map(|bytes| bytes / 3)
        .unwrap_or(512 << 20)
        .clamp(16 << 20, 2 << 30);
    crate::limits::set_memory_budget(budget);
    budget
}
impl crate::limits::Cancel for WorkControl {
    fn check(&self) -> Result<(), String> {
        WorkControl::check(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workers_share_budget_reservations_and_cancellation() {
        let work = WorkControl::new(9);
        let worker = work.clone();
        let r = worker.reserve(5).unwrap();
        assert_eq!(work.remaining(), 4);
        drop(r);
        assert_eq!(work.remaining(), 9);
        worker.cancel();
        assert_eq!(work.check().unwrap_err(), CANCELLED);
        let limited = WorkControl::new(9);
        limited.claim(1).unwrap();
        assert_eq!(limited.claim(usize::MAX).unwrap_err(), BUDGET);
        assert_eq!(limited.check().unwrap_err(), BUDGET);
    }
}
