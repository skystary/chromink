//! Coalesce background notifications per window. The OS wake-up is a hint:
//! if a nested native loop consumes it, the next UI tick still sees the flag.
use crate::framework::Window;
use chromink_core::engine::Waker;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[derive(Default)]
pub struct Wake(Arc<AtomicBool>);

impl Wake {
    pub fn for_window(window: Window) -> (Self, Waker) {
        let handle = window.0 as usize;
        Self::with_post(move || post(handle))
    }

    fn with_post(post: impl Fn() + Send + Sync + 'static) -> (Self, Waker) {
        let wake = Self::default();
        let weak = Arc::downgrade(&wake.0);
        let notify = Arc::new(move || {
            if let Some(pending) = weak.upgrade() {
                if !pending.swap(true, Ordering::AcqRel) {
                    post();
                }
            }
        });
        (wake, notify)
    }

    pub fn take(&self) -> bool {
        self.0.swap(false, Ordering::AcqRel)
    }
}

#[cfg(target_os = "macos")]
fn post(handle: usize) {
    use objc2::{msg_send, runtime::AnyObject, sel};
    let view = handle as *const AnyObject;
    // SAFETY: the canvas view lives as long as the application, and
    // performSelectorOnMainThread may be called from any thread.
    unsafe {
        let _: () = msg_send![
            &*view,
            performSelectorOnMainThread: sel!(engineReady:),
            withObject: Option::<&AnyObject>::None,
            waitUntilDone: false
        ];
    }
}

#[cfg(windows)]
fn post(handle: usize) {
    crate::system::post(handle, 1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    #[test]
    fn wakes_are_coalesced_and_stop_with_the_window() {
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let (wake, notify) = Wake::with_post(move || {
            calls.fetch_add(1, Ordering::Relaxed);
        });
        notify();
        notify();
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert!(wake.take());
        assert!(!wake.take());
        notify();
        drop(wake);
        notify();
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }
}
