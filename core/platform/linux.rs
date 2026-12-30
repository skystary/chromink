use super::*;
use crate::limits::validate_decode;
use std::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;

#[repr(C)]
struct Error {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}

type Context = c_void;
type Handle = c_void;
type Image = c_void;

const COLORSPACE_RGB: c_int = 1;
const CHROMA_INTERLEAVED_RGBA: c_int = 11;
const CHANNEL_INTERLEAVED: c_int = 10;

struct Library {
    context_alloc: unsafe extern "C" fn() -> *mut Context,
    context_free: unsafe extern "C" fn(*mut Context),
    read_from_memory:
        unsafe extern "C" fn(*mut Context, *const c_void, usize, *const c_void) -> Error,
    primary_image_handle: unsafe extern "C" fn(*mut Context, *mut *mut Handle) -> Error,
    handle_width: unsafe extern "C" fn(*const Handle) -> c_int,
    handle_height: unsafe extern "C" fn(*const Handle) -> c_int,
    handle_release: unsafe extern "C" fn(*const Handle),
    decode_image:
        unsafe extern "C" fn(*const Handle, *mut *mut Image, c_int, c_int, *const c_void) -> Error,
    plane_readonly: unsafe extern "C" fn(*const Image, c_int, *mut c_int) -> *const u8,
    image_release: unsafe extern "C" fn(*const Image),
}

// SAFETY: the table holds plain C function pointers.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

fn library() -> Result<&'static Library, String> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            // SAFETY: the symbols are libheif's documented C API with
            // these signatures; the library is never unloaded.
            unsafe {
                let handle = libc::dlopen(c"libheif.so.1".as_ptr(), libc::RTLD_NOW);
                if handle.is_null() {
                    return None;
                }
                macro_rules! symbol {
                    ($name:literal) => {{
                        let symbol = libc::dlsym(handle, $name.as_ptr());
                        if symbol.is_null() {
                            return None;
                        }
                        std::mem::transmute::<*mut c_void, _>(symbol)
                    }};
                }
                Some(Library {
                    context_alloc: symbol!(c"heif_context_alloc"),
                    context_free: symbol!(c"heif_context_free"),
                    read_from_memory: symbol!(c"heif_context_read_from_memory_without_copy"),
                    primary_image_handle: symbol!(c"heif_context_get_primary_image_handle"),
                    handle_width: symbol!(c"heif_image_handle_get_width"),
                    handle_height: symbol!(c"heif_image_handle_get_height"),
                    handle_release: symbol!(c"heif_image_handle_release"),
                    decode_image: symbol!(c"heif_decode_image"),
                    plane_readonly: symbol!(c"heif_image_get_plane_readonly"),
                    image_release: symbol!(c"heif_image_release"),
                })
            }
        })
        .as_ref()
        .ok_or_else(|| "此系统没有 libheif，无法解码 HEIC/HEIF".into())
}

fn check(error: Error) -> Result<(), String> {
    if error.code == 0 {
        return Ok(());
    }
    // SAFETY: libheif's message is a static C string.
    let message = unsafe { error.message.as_ref() }
        .map(|_| {
            unsafe { std::ffi::CStr::from_ptr(error.message) }
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_default();
    Err(format!("无法读取 HEIF：{message}"))
}

/// Run the operation with a live primary image handle.
fn with_primary<T>(
    input: Input<'_>,
    with: impl FnOnce(&Library, *mut Handle) -> Result<T, String>,
) -> Result<T, String> {
    let file;
    let data = match input {
        Input::File(path) => {
            file = crate::limits::read_file(path)?;
            &file[..]
        }
        Input::Bytes(bytes) => bytes,
    };
    let library = library()?;
    // SAFETY: the context reads `data` without copying, and `data`
    // outlives it; every object is released once.
    unsafe {
        let context = (library.context_alloc)();
        if context.is_null() {
            return Err("无法读取 HEIF：内存不足".into());
        }
        let result = check((library.read_from_memory)(
            context,
            data.as_ptr().cast(),
            data.len(),
            std::ptr::null(),
        ))
        .and_then(|()| {
            let mut handle = std::ptr::null_mut();
            check((library.primary_image_handle)(context, &mut handle))?;
            let result = with(library, handle);
            (library.handle_release)(handle);
            result
        });
        (library.context_free)(context);
        result
    }
}

pub fn images(input: Input<'_>, _: bool) -> Result<Vec<Frame>, String> {
    with_primary(input, |library, handle| {
        // SAFETY: `handle` is live for this call.
        let size = unsafe {
            (
                (library.handle_width)(handle),
                (library.handle_height)(handle),
            )
        };
        let size = (size.0.max(0) as u32, size.1.max(0) as u32);
        validate_decode(size.0, size.1)?;
        Ok(vec![(size, Orientation::NoTransforms)])
    })
}

pub fn decode(input: Input<'_>, _: Option<u32>) -> Result<RgbaImage, String> {
    with_primary(input, |library, handle| {
        // SAFETY: the decoded image holds `height` rows of `stride`
        // bytes, each with `width` RGBA pixels; it is released once.
        unsafe {
            let mut image = std::ptr::null_mut();
            check((library.decode_image)(
                handle,
                &mut image,
                COLORSPACE_RGB,
                CHROMA_INTERLEAVED_RGBA,
                std::ptr::null(),
            ))?;
            let (width, height) = (
                (library.handle_width)(handle),
                (library.handle_height)(handle),
            );
            let mut stride = 0;
            let plane = (library.plane_readonly)(image, CHANNEL_INTERLEAVED, &mut stride);
            let result = if plane.is_null() || width <= 0 || height <= 0 {
                Err("无法解码 HEIF".to_string())
            } else {
                let (width, height, stride) = (width as usize, height as usize, stride as usize);
                let mut pixels = Vec::with_capacity(width * height * 4);
                for row in 0..height {
                    let line = std::slice::from_raw_parts(plane.add(row * stride), width * 4);
                    pixels.extend_from_slice(line);
                }
                RgbaImage::from_raw(width as u32, height as u32, pixels)
                    .ok_or_else(|| "无法解码 HEIF".to_string())
            };
            (library.image_release)(image);
            result
        }
    })
}
