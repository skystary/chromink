use super::*;
use crate::limits::validate_decode;
use std::ffi::c_void;

type CFTypeRef = *const c_void;

#[repr(C)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataCreate(allocator: CFTypeRef, bytes: *const u8, length: isize) -> CFTypeRef;
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: CFTypeRef,
        buffer: *const u8,
        length: isize,
        directory: bool,
    ) -> CFTypeRef;
    fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: isize, value: *mut c_void) -> bool;
    fn CFRelease(object: CFTypeRef);
    fn CFGetTypeID(object: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetCString(string: CFTypeRef, buffer: *mut u8, size: isize, encoding: u32) -> bool;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    static kCGImagePropertyPixelWidth: CFTypeRef;
    static kCGImagePropertyPixelHeight: CFTypeRef;
    static kCGImagePropertyOrientation: CFTypeRef;
    fn CGImageSourceCopyAuxiliaryDataInfoAtIndex(
        source: CFTypeRef,
        index: usize,
        kind: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageSourceCreateWithData(data: CFTypeRef, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceCreateWithURL(url: CFTypeRef, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceGetType(source: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceGetCount(source: CFTypeRef) -> usize;
    fn CGImageSourceGetPrimaryImageIndex(source: CFTypeRef) -> usize;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageSourceCreateImageAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static kCGColorSpaceSRGB: CFTypeRef;
    static kCGColorSpaceExtendedLinearSRGB: CFTypeRef;
    fn CGImageGetBitmapInfo(image: CFTypeRef) -> u32;
    fn CGImageGetColorSpace(image: CFTypeRef) -> CFTypeRef;
    fn CGColorSpaceUsesITUR_2100TF(space: CFTypeRef) -> bool;
    fn CGColorSpaceUsesExtendedRange(space: CFTypeRef) -> bool;
    fn CGColorSpaceCreateWithName(name: CFTypeRef) -> CFTypeRef;
    fn CGImageGetWidth(image: CFTypeRef) -> usize;
    fn CGImageGetHeight(image: CFTypeRef) -> usize;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CFTypeRef,
        bitmap_info: u32,
    ) -> CFTypeRef;
    fn CGContextSetBlendMode(context: CFTypeRef, mode: i32);
    fn CGContextDrawImage(context: CFTypeRef, rect: CGRect, image: CFTypeRef);
}

const NUMBER_SINT32: isize = 3;
const BLEND_COPY: i32 = 17;
/// `kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big`.
const RGBA_PREMULTIPLIED: u32 = 1 | (4 << 12);

/// An owned Core Foundation object, released on drop.
struct Owned(CFTypeRef);

impl Owned {
    fn new(object: CFTypeRef, what: &str) -> Result<Self, String> {
        if object.is_null() {
            Err(format!("系统解码器：{what}"))
        } else {
            Ok(Self(object))
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: created by a CF "Create"/"Copy" call, released once.
        unsafe { CFRelease(self.0) };
    }
}

/// An image source over the file (read lazily by ImageIO) or, for an
/// archive member, over its bytes.
fn open_data(data: &[u8]) -> Result<Owned, String> {
    // SAFETY: the pointer and length describe `data`, which CF copies.
    unsafe {
        let bytes = Owned::new(
            CFDataCreate(std::ptr::null(), data.as_ptr(), data.len() as isize),
            "内存不足",
        )?;
        checked(CGImageSourceCreateWithData(bytes.0, std::ptr::null()))
    }
}

/// An image source the system can read, or why not.
fn checked(source: CFTypeRef) -> Result<Owned, String> {
    let source = Owned::new(source, "无法打开")?;
    // SAFETY: `source` is a live image source.
    unsafe {
        if CGImageSourceGetType(source.0).is_null() || CGImageSourceGetCount(source.0) == 0 {
            return Err("系统解码器不支持此文件".into());
        }
    }
    Ok(source)
}

fn open(input: Input<'_>) -> Result<Owned, String> {
    let path = match input {
        Input::File(path) => path,
        Input::Bytes(data) => return open_data(data),
    };
    // SAFETY: the pointer and length describe the path bytes.
    unsafe {
        let source = {
            use std::os::unix::ffi::OsStrExt;
            let name = path.as_os_str().as_bytes();
            let url = Owned::new(
                CFURLCreateFromFileSystemRepresentation(
                    std::ptr::null(),
                    name.as_ptr(),
                    name.len() as isize,
                    false,
                ),
                "路径无效",
            )?;
            CGImageSourceCreateWithURL(url.0, std::ptr::null())
        };
        checked(source)
    }
}

fn number(dictionary: CFTypeRef, key: CFTypeRef) -> Option<i32> {
    let mut value = 0i32;
    // SAFETY: `dictionary` is a live CFDictionary; the value, when
    // present, is a CFNumber read into an i32.
    unsafe {
        let object = CFDictionaryGetValue(dictionary, key);
        (!object.is_null()
            && CFNumberGetValue(object, NUMBER_SINT32, (&mut value as *mut i32).cast()))
        .then_some(value)
    }
}

fn properties(source: &Owned, index: usize) -> Result<((u32, u32), Orientation), String> {
    // SAFETY: `source` is live; the keys are ImageIO constants.
    let (width, height, orientation) = unsafe {
        let properties = Owned::new(
            CGImageSourceCopyPropertiesAtIndex(source.0, index, std::ptr::null()),
            "没有图像属性",
        )?;
        (
            number(properties.0, kCGImagePropertyPixelWidth),
            number(properties.0, kCGImagePropertyPixelHeight),
            number(properties.0, kCGImagePropertyOrientation),
        )
    };
    let (width, height) = (
        width.ok_or("系统解码器：没有宽度")? as u32,
        height.ok_or("系统解码器：没有高度")? as u32,
    );
    validate_decode(width, height)?;
    let orientation = orientation
        .and_then(|value| Orientation::from_exif(value.try_into().ok()?))
        .unwrap_or(Orientation::NoTransforms);
    Ok(((width, height), orientation))
}

pub fn images(input: Input<'_>, frames: bool) -> Result<Vec<Frame>, String> {
    let source = open(input)?;
    // SAFETY: `source` is a live image source.
    let (count, primary) = unsafe {
        (
            CGImageSourceGetCount(source.0),
            CGImageSourceGetPrimaryImageIndex(source.0),
        )
    };
    if !frames {
        return Ok(vec![properties(&source, primary)?]);
    }
    (0..frame_count(count)?)
        .map(|index| properties(&source, index))
        .collect()
}

pub fn decode(input: Input<'_>, index: Option<u32>) -> Result<RgbaImage, String> {
    render(&open(input)?, index)
}

fn render(source: &Owned, index: Option<u32>) -> Result<RgbaImage, String> {
    // SAFETY: every object is checked for null and owned until drop;
    // the bitmap context draws into `pixels`, which outlives it and
    // holds `height` rows of `width * 4` bytes.
    unsafe {
        let index = index.map_or_else(
            || CGImageSourceGetPrimaryImageIndex(source.0),
            |i| i as usize,
        );
        let image = Owned::new(
            CGImageSourceCreateImageAtIndex(source.0, index, std::ptr::null()),
            "无法解码",
        )?;
        let (width, height) = (CGImageGetWidth(image.0), CGImageGetHeight(image.0));
        let (w, h) = (
            u32::try_from(width).map_err(|_| "图像过宽")?,
            u32::try_from(height).map_err(|_| "图像过高")?,
        );
        validate_decode(w, h)?;
        let mut pixels = vec![0u8; width * height * 4];
        let space = Owned::new(CGColorSpaceCreateWithName(kCGColorSpaceSRGB), "没有 sRGB")?;
        let context = Owned::new(
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                width,
                height,
                8,
                width * 4,
                space.0,
                RGBA_PREMULTIPLIED,
            ),
            "无法创建画布",
        )?;
        CGContextSetBlendMode(context.0, BLEND_COPY);
        let rect = CGRect {
            x: 0.0,
            y: 0.0,
            width: width as f64,
            height: height as f64,
        };
        CGContextDrawImage(context.0, rect, image.0);
        drop(context);
        Ok(demultiply(w, h, pixels))
    }
}

/// A CFString's text.
fn text(object: CFTypeRef) -> Option<String> {
    // SAFETY: the type is checked before reading the string.
    unsafe {
        if object.is_null() || CFGetTypeID(object) != CFStringGetTypeID() {
            return None;
        }
        let mut buffer = [0u8; 512];
        const UTF8: u32 = 0x0800_0100;
        if !CFStringGetCString(object, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) {
            return None;
        }
        std::ffi::CStr::from_bytes_until_nul(&buffer)
            .ok()?
            .to_str()
            .ok()
            .map(str::to_owned)
    }
}

/// A global CF constant that only newer systems export; `None` before.
fn optional_constant(name: &std::ffi::CStr) -> Option<CFTypeRef> {
    // SAFETY: the symbol, when present, is a `const CFStringRef`.
    unsafe {
        let symbol = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        (!symbol.is_null())
            .then(|| *(symbol as *const CFTypeRef))
            .filter(|value| !value.is_null())
    }
}

pub fn is_raw(input: Input<'_>) -> bool {
    // SAFETY: `source` is live; the type is a borrowed CFString.
    open(input).is_ok_and(|source| unsafe {
        text(CGImageSourceGetType(source.0)).is_some_and(|kind| kind.contains("raw-image"))
    })
}

/// `kCGImageAlphaPremultipliedLast | kCGBitmapFloatComponents |
/// kCGBitmapByteOrder16Little`: RGBA half floats.
const RGBA_HALF: u32 = 1 | (1 << 8) | (1 << 12);

pub fn hdr(input: Input<'_>, index: Option<u32>, max_side: u32) -> Option<HdrPixels> {
    let source = open(input).ok()?;
    // SAFETY: as in `decode`; the context draws into `pixels`, which
    // outlives it and holds `height` rows of `width * 4` half floats.
    unsafe {
        let index = index.map_or_else(
            || CGImageSourceGetPrimaryImageIndex(source.0),
            |i| i as usize,
        );
        let gain_map = [
            c"kCGImageAuxiliaryDataTypeHDRGainMap",
            c"kCGImageAuxiliaryDataTypeISOGainMap",
        ]
        .into_iter()
        .filter_map(optional_constant)
        .any(|kind| {
            Owned::new(
                CGImageSourceCopyAuxiliaryDataInfoAtIndex(source.0, index, kind),
                "",
            )
            .is_ok()
        });
        let image = if gain_map {
            // Gain maps are applied by ImageIO from macOS 14 on.
            let key = optional_constant(c"kCGImageSourceDecodeRequest")?;
            let value = optional_constant(c"kCGImageSourceDecodeToHDR")?;
            let options = Owned::new(
                CFDictionaryCreate(
                    std::ptr::null(),
                    &key,
                    &value,
                    1,
                    (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                    (&raw const kCFTypeDictionaryValueCallBacks).cast(),
                ),
                "",
            )
            .ok()?;
            Owned::new(
                CGImageSourceCreateImageAtIndex(source.0, index, options.0),
                "",
            )
            .ok()?
        } else {
            let image = Owned::new(
                CGImageSourceCreateImageAtIndex(source.0, index, std::ptr::null()),
                "",
            )
            .ok()?;
            let space = CGImageGetColorSpace(image.0);
            let float = CGImageGetBitmapInfo(image.0) & (1 << 8) != 0;
            let extended = !space.is_null()
                && (CGColorSpaceUsesITUR_2100TF(space) || CGColorSpaceUsesExtendedRange(space));
            if !(float || extended) {
                return None;
            }
            image
        };
        let (width, height) = (CGImageGetWidth(image.0), CGImageGetHeight(image.0));
        let scale = (f64::from(max_side) / width.max(height) as f64).min(1.0);
        let width = ((width as f64 * scale).round() as usize).max(1);
        let height = ((height as f64 * scale).round() as usize).max(1);
        validate_decode(width as u32, height as u32).ok()?;
        let mut pixels = vec![0u16; width * height * 4];
        let space = Owned::new(
            CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearSRGB),
            "",
        )
        .ok()?;
        let context = Owned::new(
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                width,
                height,
                16,
                width * 8,
                space.0,
                RGBA_HALF,
            ),
            "",
        )
        .ok()?;
        CGContextSetBlendMode(context.0, BLEND_COPY);
        let rect = CGRect {
            x: 0.0,
            y: 0.0,
            width: width as f64,
            height: height as f64,
        };
        CGContextDrawImage(context.0, rect, image.0);
        drop(context);
        HdrPixels::from_raw(width as u32, height as u32, pixels)
    }
}

/// Premultiplied RGBA (tiny-skia, Core Graphics) to straight RGBA.
fn demultiply(width: u32, height: u32, mut data: Vec<u8>) -> RgbaImage {
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(width, height, data).expect("pixmap matches its size")
}
