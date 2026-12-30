//! Native services exposed to the shared application. Event adapters depend on
//! the application, so this module never imports a window callback or App.
pub use crate::associations;
pub use crate::draw;
pub use crate::live;
pub use crate::system::*;
pub use crate::wake::Wake;

pub use crate::framework::{Window, WindowFrame};
use chromink_core::{
    codec,
    controller::{Answer, Host},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Platform services core asks for: dialogs, printing, the window title.
impl Host for Window {
    fn confirm_unsaved(&mut self, count: usize) -> Answer {
        confirm_unsaved(count)
    }

    fn save_path(
        &mut self,
        title: &str,
        directory: &Path,
        name: &str,
        extension: &str,
    ) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_directory(directory)
            .set_title(title)
            .set_file_name(name)
            .add_filter(extension.to_uppercase(), &[extension])
            .save_file()
    }

    fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }

    fn print(&mut self, image: &image::RgbaImage) -> Result<bool, String> {
        print_image(image)
    }

    fn set_title(&mut self, title: &str) {
        set_window_title(*self, title);
    }

    fn play_live(&mut self, movie: &Path, fill: bool) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        return live::play(self.ns_view(), movie, fill);
        #[cfg(windows)]
        return play_live(*self, movie, fill);
    }
}

pub fn pick_image() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("选择图片、PDF 或压缩包")
        .add_filter(
            "图片、PDF 与压缩包",
            &[codec::FORMATS, codec::ARCHIVE_EXTENSIONS].concat(),
        )
        .pick_file()
}

pub fn set_hdr(window: Window, hdr: Option<&Arc<codec::HdrImage>>) {
    #[cfg(target_os = "macos")]
    crate::hdr::set(window.ns_view(), hdr);
    #[cfg(windows)]
    let _ = (window, hdr);
}

pub const NOTIFICATIONS_ON_CANVAS: bool = cfg!(windows);

pub fn shortcut(label: &str) -> std::borrow::Cow<'_, str> {
    #[cfg(target_os = "macos")]
    return label.into();
    #[cfg(windows)]
    return label
        .replace('⌘', "Ctrl+")
        .replace('⌥', "Alt+")
        .replace('⇧', "Shift+")
        .replace("Ctrl+ +", "Ctrl +")
        .replace("Alt+（", "Alt（")
        .into();
}

pub const SHORTCUT_WIDTH: i32 = if cfg!(windows) { 214 } else { 150 };

/// Translate a top-left client rect into the platform's screen coordinates.
pub fn image_frame(window: Window, rect: crate::framework::RectD) -> WindowFrame {
    let (x, y) = screen_point(window, rect.x.round() as i32, rect.y.round() as i32);
    let height = rect.h.round().max(100.);
    WindowFrame {
        x,
        y: if cfg!(target_os = "macos") {
            y - height
        } else {
            y
        },
        width: rect.w.round().max(100.),
        height,
    }
}

#[cfg(target_os = "macos")]
pub fn borderless(_: Window, _: bool) {} // AppKit chrome is inside the content view.
