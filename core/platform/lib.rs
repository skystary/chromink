//! Native services shared by the desktop and the format libraries.
//! This crate does not know about galleries, archives, codecs or the UI.
use image::{metadata::Orientation, RgbaImage};
use std::path::Path;

pub mod control;
pub mod limits;

#[cfg(target_vendor = "apple")]
#[path = "macos/imageio.rs"]
pub mod imageio;

#[cfg(target_vendor = "apple")]
#[path = "macos/decode.rs"]
mod native;
#[cfg(windows)]
#[path = "windows.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod native;

/// A native file or a complete encoded image already in memory.
#[derive(Clone, Copy)]
pub enum Input<'a> {
    File(&'a Path),
    Bytes(&'a [u8]),
}

/// Stored dimensions and the transform required for upright display.
pub type Frame = ((u32, u32), Orientation);
pub type HdrPixels = image::ImageBuffer<image::Rgba<u16>, Vec<u16>>;

#[cfg(any(target_vendor = "apple", windows, test))]
fn frame_count(count: usize) -> Result<usize, String> {
    match count {
        0 => Err("文件没有可解码的帧".into()),
        1..=4096 => Ok(count),
        _ => Err("多页文件超过 4096 项上限".into()),
    }
}

#[cfg(any(target_vendor = "apple", windows))]
pub use native::is_raw;
pub use native::{decode, images};
#[cfg(not(any(target_vendor = "apple", windows)))]
pub fn is_raw(_: Input<'_>) -> bool {
    false
}

#[cfg(target_vendor = "apple")]
pub use native::hdr;
#[cfg(not(target_vendor = "apple"))]
pub fn hdr(_: Input<'_>, _: Option<u32>, _: u32) -> Option<HdrPixels> {
    None
}

/// Preserve user-redirected Windows folders. On macOS the conventional
/// folders are relative to the same home directory as the shell.
pub fn download_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_vendor = "apple")]
    return std::env::home_dir().map(|home| home.join("Downloads"));
    #[cfg(windows)]
    return native::known_folder(&windows::Win32::UI::Shell::FOLDERID_Downloads);
    #[cfg(target_os = "linux")]
    return dirs::download_dir();
}

pub fn picture_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_vendor = "apple")]
    return std::env::home_dir().map(|home| home.join("Pictures"));
    #[cfg(windows)]
    return native::known_folder(&windows::Win32::UI::Shell::FOLDERID_Pictures);
    #[cfg(target_os = "linux")]
    return dirs::picture_dir();
}

/// Use the local clock configured by the OS for notification timestamps.
pub fn local_time() -> String {
    #[cfg(unix)]
    let (hour, minute) = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
        // localtime_r writes the caller's buffer, including local DST rules.
        if libc::localtime_r(&now, tm.as_mut_ptr()).is_null() {
            return String::new();
        }
        let tm = tm.assume_init();
        (tm.tm_hour, tm.tm_min)
    };
    #[cfg(windows)]
    let (hour, minute) = {
        let tm = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        (tm.wHour, tm.wMinute)
    };
    format!("{hour:02}:{minute:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_frame_limit_is_inclusive() {
        for count in [0, 4097, usize::MAX] {
            assert!(frame_count(count).is_err(), "{count}");
        }
        for count in [1, 4096] {
            assert_eq!(frame_count(count), Ok(count));
        }
    }
}
