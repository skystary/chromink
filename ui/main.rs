#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
pub mod associations;
mod canvas;
#[cfg(target_os = "macos")]
mod controls;
pub mod draw;
mod framework;
pub mod hdr;
mod input;
pub mod live;
#[cfg(target_os = "macos")]
mod menu;
mod platform;
mod system;
mod wake;
#[cfg(target_os = "macos")]
mod window;
#[cfg(windows)]
#[path = "windows.rs"]
mod window;

use std::path::PathBuf;

fn startup_path_from<I>(mut arguments: I) -> Option<PathBuf>
where
    I: Iterator<Item = std::ffi::OsString>,
{
    let first = arguments.next()?;
    if first.as_encoded_bytes().starts_with(b"-") || first.is_empty() {
        return None;
    }
    let path = PathBuf::from(&first);
    if path.exists() {
        Some(path)
    } else {
        None
    }
}

fn main() {
    let startup = startup_path_from(std::env::args_os().skip(1));
    if let Err(error) = window::run(startup) {
        eprintln!("无法启动 Chromink：{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
