//! Format policy stays here. Only this layer resolves virtual archive paths.
use crate::{source, Format, HdrPixels};
use chromink_platform::{self as native, Frame, Input};
use image::RgbaImage;
use std::path::Path;

/// Whether the system decoder is tried first for `format`.
pub(crate) fn handles(format: Format) -> bool {
    if cfg!(target_vendor = "apple") {
        matches!(
            format,
            Format::Png
                | Format::Jpeg
                | Format::Gif
                | Format::Bmp
                | Format::WebP
                | Format::Tiff
                | Format::Tga
                | Format::Jpeg2000
                | Format::Ico
                | Format::Exr
                | Format::Hdr
                | Format::JpegXl
                | Format::Avif
                | Format::Heic
                | Format::Psd
                | Format::Raw
        )
    } else if cfg!(windows) {
        matches!(format, Format::Heic | Format::Raw)
    } else if cfg!(target_os = "linux") {
        format == Format::Heic
    } else {
        false
    }
}

fn with_input<T>(
    path: &Path,
    read: impl FnOnce(Input<'_>) -> Result<T, String>,
) -> Result<T, String> {
    if crate::archive::split(path).is_some() {
        let data = source::read(path)?;
        read(Input::Bytes(&data))
    } else {
        read(Input::File(path))
    }
}

pub(crate) fn images(path: &Path, frames: bool) -> Result<Vec<Frame>, String> {
    with_input(path, |input| native::images(input, frames))
}
pub(crate) fn decode(path: &Path, index: Option<u32>) -> Result<RgbaImage, String> {
    with_input(path, |input| native::decode(input, index))
}
#[cfg(target_vendor = "apple")]
pub(crate) fn decode_data(data: &[u8]) -> Result<RgbaImage, String> {
    native::decode(Input::Bytes(data), None)
}
pub(crate) fn is_raw(path: &Path) -> bool {
    with_input(path, |input| Ok(native::is_raw(input))).unwrap_or(false)
}
pub(crate) fn hdr(path: &Path, index: Option<u32>, max_side: u32) -> Option<HdrPixels> {
    if !cfg!(target_vendor = "apple") {
        return None;
    }
    with_input(path, |input| Ok(native::hdr(input, index, max_side)))
        .ok()
        .flatten()
}
