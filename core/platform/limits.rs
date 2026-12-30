//! Limits shared by the native and built-in decoders: the pixel ceiling, the memory budget set by
//! the application core, and cooperative cancellation.
use std::sync::atomic::{AtomicUsize, Ordering};

/// Largest image accepted, in pixels.
pub const MAX_PIXELS: u64 = 128_000_000;

/// Cooperative cancellation polled by long decodes. The platform
/// `WorkControl` implements it; `()` never cancels.
pub trait Cancel {
    fn check(&self) -> Result<(), String>;
}

impl Cancel for () {
    fn check(&self) -> Result<(), String> {
        Ok(())
    }
}

static BUDGET: AtomicUsize = AtomicUsize::new(512 << 20);

/// Bytes a single decode may use. The application core measures the system
/// and sets it ([`set_memory_budget`]); until then a fixed 512 MB applies.
pub fn memory_budget() -> usize {
    BUDGET.load(Ordering::Relaxed)
}

/// Set the decode budget. Called by the scheduler, never by decoders.
pub fn set_memory_budget(bytes: usize) {
    BUDGET.store(bytes.max(16 << 20), Ordering::Relaxed);
}

pub fn validate_decode(width: u32, height: u32) -> Result<(), String> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || pixels > MAX_PIXELS || pixels.saturating_mul(12) > memory_budget() as u64 {
        return Err("输入图像超过当前可用内存预算，请缩小图片或释放内存".into());
    }
    Ok(())
}

/// Read an encoded file subject to the same ceiling even if it grows during the read.
pub fn read_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let fail = |e| format!("无法读取 {}：{e}", path.display());
    let file = std::fs::File::open(path).map_err(fail)?;
    let size = file.metadata().map_err(fail)?.len();
    let limit = memory_budget();
    if size > limit as u64 {
        return Err("文件超过当前内存预算".into());
    }
    let mut data = Vec::with_capacity(size as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(fail)?;
    if data.len() > limit {
        return Err("文件超过当前内存预算".into());
    }
    Ok(data)
}

#[cfg(windows)]
pub fn available_memory() -> Option<usize> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the OS writes into the supplied structure synchronously.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    usize::try_from(status.ullAvailPhys).ok()
}

#[cfg(target_vendor = "apple")]
pub fn available_memory() -> Option<usize> {
    extern "C" {
        fn ink_available_memory() -> usize;
    }
    // SAFETY: the system call takes no pointers and returns bytes, or 0 on failure.
    std::num::NonZeroUsize::new(unsafe { ink_available_memory() }).map(|size| size.get())
}

#[cfg(all(unix, not(target_vendor = "apple")))]
pub fn available_memory() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text
        .lines()
        .find(|line| line.starts_with("MemAvailable:"))?;
    let kb = line.split_whitespace().nth(1)?.parse::<usize>().ok()?;
    Some(kb.saturating_mul(1024))
}
#[cfg(not(any(windows, unix)))]
pub fn available_memory() -> Option<usize> {
    None
}
