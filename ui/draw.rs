//! Shared canvas commands. Native image handles belong to the platform renderer.
#![allow(clippy::too_many_arguments)]
use std::ffi::c_void;
use std::ptr::NonNull;

#[repr(C)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}
#[repr(C)]
struct Font {
    size: f32,
    color: u32,
    bold: bool,
    center: bool,
    wrap: bool,
    ellipsis: bool,
}

extern "C" {
    fn ink_image(bytes: *const u8, w: i32, h: i32) -> *mut c_void;
    fn ink_release(image: *mut c_void);
    fn ink_draw(ctx: *mut c_void, image: *mut c_void, rect: Rect);
    fn ink_icon(ctx: *mut c_void, rect: Rect);
    fn ink_clip(ctx: *mut c_void, rect: Rect);
    fn ink_restore(ctx: *mut c_void);
    fn ink_rect(ctx: *mut c_void, rect: Rect, radius: i32, color: u32, stroke: f32);
    fn ink_line(ctx: *mut c_void, x: i32, y: i32, x2: i32, y2: i32, color: u32, width: f32);
    fn ink_ellipse(ctx: *mut c_void, rect: Rect, color: u32, fill: bool);
    fn ink_text(ctx: *mut c_void, text: *const u8, len: usize, rect: Rect, font: Font) -> i32;
}

pub struct UiImage {
    handle: NonNull<c_void>,
    pub width: u32,
    pub height: u32,
}
impl UiImage {
    pub fn from_rgba(source: &image::RgbaImage) -> Option<Self> {
        let (width, height) = source.dimensions();
        if width == 0 || height == 0 {
            return None;
        }
        // Both renderers copy pixels before returning a retained handle.
        let handle = NonNull::new(unsafe {
            ink_image(
                source.as_ptr(),
                width.try_into().ok()?,
                height.try_into().ok()?,
            )
        })?;
        Some(Self {
            handle,
            width,
            height,
        })
    }
    #[cfg(target_os = "macos")]
    pub fn cg_image(&self) -> &objc2_core_graphics::CGImage {
        unsafe { self.handle.cast().as_ref() }
    }
}
impl Drop for UiImage {
    fn drop(&mut self) {
        unsafe { ink_release(self.handle.as_ptr()) }
    }
}

// Only constructed for the duration of the native paint callback.
pub struct Painter(pub(crate) *mut c_void);
impl Painter {
    pub fn fill(&self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        self.round_rect(x, y, w, h, 0, color)
    }
    pub fn round_rect(&self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: u32) {
        unsafe { ink_rect(self.0, Rect { x, y, w, h }, radius, color, 0.0) }
    }
    pub fn stroke_round(
        &self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        color: u32,
        width: f32,
    ) {
        unsafe { ink_rect(self.0, Rect { x, y, w, h }, radius, color, width) }
    }
    pub fn line(&self, x: i32, y: i32, x2: i32, y2: i32, color: u32, width: f32) {
        unsafe { ink_line(self.0, x, y, x2, y2, color, width) }
    }
    pub fn ellipse(&self, x: i32, y: i32, w: i32, h: i32, color: u32, fill: bool) {
        unsafe { ink_ellipse(self.0, Rect { x, y, w, h }, color, fill) }
    }
    pub fn image(&self, image: &UiImage, x: i32, y: i32, w: i32, h: i32) {
        if w > 0 && h > 0 {
            unsafe { ink_draw(self.0, image.handle.as_ptr(), Rect { x, y, w, h }) }
        }
    }
    pub fn image_visible(
        &mut self,
        image: &UiImage,
        dst: (i32, i32, i32, i32),
        clip: (i32, i32, i32, i32),
    ) {
        self.clip(clip.0, clip.1, clip.2, clip.3);
        self.image(image, dst.0, dst.1, dst.2, dst.3);
        self.reset_clip();
    }
    pub fn clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        unsafe { ink_clip(self.0, Rect { x, y, w, h }) }
    }
    pub fn reset_clip(&mut self) {
        unsafe { ink_restore(self.0) }
    }
    pub fn text(
        &mut self,
        text: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        size: f32,
        color: u32,
        bold: bool,
        align: TextAlign,
        wrap: bool,
        ellipsis: bool,
    ) {
        if w <= 0 || h <= 0 || text.is_empty() {
            return;
        }
        let font = Font {
            size,
            color,
            bold,
            center: matches!(align, TextAlign::Center),
            wrap,
            ellipsis,
        };
        unsafe {
            ink_text(self.0, text.as_ptr(), text.len(), Rect { x, y, w, h }, font);
        }
    }
    fn measure(&self, text: &str, w: i32, size: f32, bold: bool) -> i32 {
        let font = Font {
            size,
            color: 0,
            bold,
            center: false,
            wrap: w > 0,
            ellipsis: false,
        };
        unsafe {
            ink_text(
                self.0,
                text.as_ptr(),
                text.len(),
                Rect {
                    x: 0,
                    y: 0,
                    w,
                    h: 0,
                },
                font,
            )
        }
    }
    pub fn wrapped_height(&self, text: &str, width: i32, size: f32, bold: bool) -> i32 {
        self.measure(text, width, size, bold)
    }
    pub fn text_width(&self, text: &str, size: f32, bold: bool) -> i32 {
        self.measure(text, 0, size, bold)
    }
    pub fn app_icon(&self, x: i32, y: i32, size: i32) {
        unsafe {
            ink_icon(
                self.0,
                Rect {
                    x,
                    y,
                    w: size,
                    h: size,
                },
            )
        }
    }
}
pub fn argb(alpha: u8, r: u8, g: u8, b: u8) -> u32 {
    ((alpha as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    argb(255, r, g, b)
}

#[derive(Clone, Copy)]
pub enum TextAlign {
    Left,
    Center,
}

#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    pub bg: u32,
    pub surface: u32,
    pub hover: u32,
    pub text: u32,
    pub muted: u32,
    pub line: u32,
    pub accent: u32,
    pub folder: u32,
}

impl Theme {
    pub fn detect(system_is_dark: fn() -> bool) -> Self {
        let dark = match std::env::var("CHROMINK_THEME").ok().as_deref() {
            Some(value) if value.eq_ignore_ascii_case("dark") => true,
            Some(value) if value.eq_ignore_ascii_case("light") => false,
            _ => system_is_dark(),
        };
        if dark {
            Self {
                dark,
                bg: rgb(23, 27, 35),
                surface: rgb(32, 38, 48),
                hover: rgb(42, 51, 80),
                text: rgb(225, 231, 240),
                muted: rgb(163, 175, 194),
                line: rgb(57, 66, 81),
                accent: rgb(110, 131, 220),
                folder: rgb(87, 168, 162),
            }
        } else {
            Self {
                dark,
                bg: rgb(237, 241, 246),
                surface: rgb(255, 255, 255),
                hover: rgb(241, 243, 255),
                text: rgb(39, 51, 68),
                muted: rgb(113, 128, 150),
                line: rgb(217, 224, 233),
                accent: rgb(67, 86, 189),
                folder: rgb(87, 168, 162),
            }
        }
    }
    pub fn panel_bg(&self) -> u32 {
        self.surface
    }
}
