//! Native services for the platform facade. Independent of the app and event adapters.
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(windows)]
pub use windows_impl::*;

#[cfg(target_os = "macos")]
#[allow(deprecated)]
mod macos {
    use crate::{
        draw::UiImage,
        framework::{Window, WindowFrame},
    };
    use objc2::{rc::Retained, AnyThread, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSApplication, NSImage,
        NSImageScaling, NSImageView, NSPasteboard, NSPasteboardTypeString, NSPrintInfo,
        NSPrintOperation, NSView, NSWindow, NSWindowStyleMask, NSWorkspace,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL};
    use std::sync::atomic::{AtomicBool, Ordering};

    pub(crate) static ALLOW_TERMINATE: AtomicBool = AtomicBool::new(false);

    impl Window {
        fn ns_window(&self) -> Option<Retained<NSWindow>> {
            self.ns_view().window()
        }

        pub(crate) fn ns_view(&self) -> &NSView {
            // The native adapter supplies a retained NSView subclass on the main thread.
            unsafe { &*self.0.cast::<NSView>() }
        }
    }

    pub fn is_dark() -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let appearance = NSApplication::sharedApplication(mtm).effectiveAppearance();
        let name = appearance.name();
        unsafe {
            name.isEqualToString(objc2_app_kit::NSAppearanceNameDarkAqua)
                || name.isEqualToString(objc2_app_kit::NSAppearanceNameVibrantDark)
        }
    }

    /// Ask whether to save the edit-session changes of `count` images.
    pub fn confirm_unsaved(count: usize) -> chromink_core::controller::Answer {
        use chromink_core::controller::Answer as Unsaved;
        let Some(mtm) = MainThreadMarker::new() else {
            return Unsaved::Cancel;
        };
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str(&format!(
            "{count} 张图片有未保存的编辑"
        )));
        alert.setInformativeText(&NSString::from_str(
            "离开前是否保存？保存使用当前导出设置；不保存会清除这些图片的全部修改。",
        ));
        alert.addButtonWithTitle(&NSString::from_str(if count > 1 {
            "全部保存"
        } else {
            "保存"
        }));
        alert.addButtonWithTitle(&NSString::from_str("不保存"));
        alert.addButtonWithTitle(&NSString::from_str("取消"));
        let response = alert.runModal();
        if response == NSAlertFirstButtonReturn {
            Unsaved::Save
        } else if response == NSAlertSecondButtonReturn {
            Unsaved::Discard
        } else {
            Unsaved::Cancel
        }
    }

    pub fn copy_text(text: &str) {
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        unsafe {
            pasteboard.setString_forType(&NSString::from_str(text), NSPasteboardTypeString);
        }
    }

    pub fn open_url(url: &str) -> bool {
        let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
            return false;
        };
        NSWorkspace::sharedWorkspace().openURL(&url)
    }

    pub fn terminate() {
        ALLOW_TERMINATE.store(true, Ordering::SeqCst);
        if let Some(mtm) = MainThreadMarker::new() {
            NSApplication::sharedApplication(mtm).terminate(None);
        }
    }

    pub fn print_image(image: &image::RgbaImage) -> Result<bool, String> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err("必须在主线程打印".into());
        };
        let Some(ui_image) = UiImage::from_rgba(image) else {
            return Err("无法创建打印图像".into());
        };
        let size = NSSize::new(image.width() as f64, image.height() as f64);
        let ns_image = NSImage::initWithCGImage_size(NSImage::alloc(), ui_image.cg_image(), size);
        let view = NSImageView::initWithFrame(
            NSImageView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), size),
        );
        view.setImage(Some(&ns_image));
        view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        let print_info = NSPrintInfo::sharedPrintInfo();
        let page = print_info.imageablePageBounds();
        let scale = (page.size.width / size.width)
            .min(page.size.height / size.height)
            .min(1.0);
        view.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(size.width * scale, size.height * scale),
        ));
        let operation = NSPrintOperation::printOperationWithView_printInfo(&view, &print_info);
        operation.setShowsPrintPanel(true);
        operation.setShowsProgressPanel(false);
        Ok(operation.runOperation())
    }

    pub fn invalidate(window: Window) {
        window.ns_view().setNeedsDisplay(true);
    }

    pub fn pixel_scale(window: Window) -> f64 {
        window
            .ns_window()
            .map_or(1.0, |win| win.backingScaleFactor().max(1.0))
    }

    pub fn view_size(window: Window) -> (i32, i32) {
        let bounds = window.ns_view().bounds();
        (
            bounds.size.width.round().max(1.0) as i32,
            bounds.size.height.round().max(1.0) as i32,
        )
    }

    pub fn set_window_title(window: Window, title: &str) {
        if let Some(ns_window) = window.ns_window() {
            ns_window.setTitle(&NSString::from_str(title));
        }
    }

    pub fn window_frame(window: Window) -> WindowFrame {
        let Some(ns_window) = window.ns_window() else {
            return WindowFrame {
                width: 1280.0,
                height: 860.0,
                ..WindowFrame::default()
            };
        };
        let frame = ns_window.frame();
        WindowFrame {
            x: frame.origin.x,
            y: frame.origin.y,
            width: frame.size.width,
            height: frame.size.height,
        }
    }

    pub fn screen_point(window: Window, x: i32, y: i32) -> (f64, f64) {
        let frame = window_frame(window);
        (frame.x + x as f64, frame.y + frame.height - y as f64)
    }

    pub fn set_window_frame(window: Window, frame: WindowFrame) {
        let Some(ns_window) = window.ns_window() else {
            return;
        };
        ns_window.setFrame_display(
            NSRect::new(
                NSPoint::new(frame.x, frame.y),
                NSSize::new(frame.width.max(100.0), frame.height.max(100.0)),
            ),
            true,
        );
    }

    pub fn minimize(window: Window) {
        if let Some(ns_window) = window.ns_window() {
            ns_window.miniaturize(None);
        }
    }

    pub fn maximize(window: Window) {
        if let Some(ns_window) = window.ns_window() {
            ns_window.zoom(None);
        }
    }

    pub fn set_topmost(window: Window, topmost: bool) {
        if let Some(ns_window) = window.ns_window() {
            ns_window.setLevel(if topmost {
                objc2_app_kit::NSFloatingWindowLevel
            } else {
                objc2_app_kit::NSNormalWindowLevel
            });
        }
    }

    pub fn toggle_fullscreen(window: Window) -> bool {
        let Some(ns_window) = window.ns_window() else {
            return false;
        };
        let next = !ns_window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen);
        ns_window.toggleFullScreen(None);
        next
    }
}

#[cfg(windows)]
mod windows_impl {
    use crate::{
        framework::{Window, WindowFrame},
        live,
    };
    use chromink_core::controller::Answer;
    use std::path::Path;
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{PostMessageW, SetWindowTextW, WM_APP},
    };

    extern "C" {
        fn ink_geometry(h: Window, kind: i32, frame: &mut WindowFrame);
        fn ink_window_action(h: Window, action: i32);
        fn ink_fullscreen(h: Window) -> bool;
        fn ink_borderless(h: Window, enabled: bool);
        fn ink_dark() -> bool;
        fn ink_clipboard(text: *const u16, bytes: usize);
        fn ink_print(rgba: *const u8, w: i32, h: i32) -> i32;
        fn ink_unsaved(text: *const u16) -> i32;
    }
    pub fn post(handle: usize, code: u32) {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(handle as *mut _)),
                WM_APP + code,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
    pub fn play_live(h: Window, movie: &Path, fill: bool) -> Result<(), String> {
        let (w, height) = view_size(h);
        let handle = h.0 as usize;
        live::play(
            HWND(h.0),
            (0, 0, w, height),
            movie,
            fill,
            Box::new(move || post(handle, 2)),
        )
    }
    pub fn is_dark() -> bool {
        unsafe { ink_dark() }
    }
    pub fn pixel_scale(_: Window) -> f64 {
        1.0
    }
    pub fn view_size(h: Window) -> (i32, i32) {
        let mut f = WindowFrame::default();
        unsafe { ink_geometry(h, 0, &mut f) };
        (f.width as i32, f.height as i32)
    }
    pub fn window_frame(h: Window) -> WindowFrame {
        let mut f = WindowFrame::default();
        unsafe { ink_geometry(h, 1, &mut f) };
        f
    }
    pub fn set_window_frame(h: Window, mut f: WindowFrame) {
        unsafe { ink_geometry(h, 2, &mut f) }
    }
    pub fn screen_point(h: Window, x: i32, y: i32) -> (f64, f64) {
        let mut f = WindowFrame {
            x: x as f64,
            y: y as f64,
            ..Default::default()
        };
        unsafe { ink_geometry(h, 3, &mut f) };
        (f.x, f.y)
    }
    pub fn invalidate(h: Window) {
        unsafe { ink_window_action(h, 0) }
    }
    pub fn maximize(h: Window) {
        unsafe { ink_window_action(h, 2) }
    }
    pub fn set_topmost(h: Window, top: bool) {
        unsafe { ink_window_action(h, if top { 3 } else { 4 }) }
    }
    pub fn terminate() {
        unsafe { ink_window_action(Window(std::ptr::null_mut()), 5) }
    }
    pub fn toggle_fullscreen(h: Window) -> bool {
        unsafe { ink_fullscreen(h) }
    }
    pub fn borderless(h: Window, on: bool) {
        unsafe { ink_borderless(h, on) }
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }
    pub fn set_window_title(h: Window, title: &str) {
        unsafe {
            let _ = SetWindowTextW(HWND(h.0), windows::core::PCWSTR(wide(title).as_ptr()));
        }
    }
    pub fn copy_text(text: &str) {
        let text = wide(text);
        unsafe { ink_clipboard(text.as_ptr(), text.len() * 2) }
    }
    pub fn confirm_unsaved(n: usize) -> Answer {
        let text = wide(&format!("是否保存 {n} 张图片的编辑？"));
        match unsafe { ink_unsaved(text.as_ptr()) } {
            6 => Answer::Save,
            7 => Answer::Discard,
            _ => Answer::Cancel,
        }
    }
    pub fn print_image(image: &image::RgbaImage) -> Result<bool, String> {
        match unsafe { ink_print(image.as_ptr(), image.width() as i32, image.height() as i32) } {
            1 => Ok(true),
            0 => Ok(false),
            _ => Err("打印失败".into()),
        }
    }
}
