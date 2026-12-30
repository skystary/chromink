//! Formats decoded by the `image` crate: PNG, JPEG, BMP, WebP, TGA, ICO,
//! OpenEXR, Radiance HDR and animated GIF frames. Pixels are returned as
//! stored; the EXIF orientation is reported separately so callers decide
//! whether to apply it. Floating-point (scene-linear) images are tone-mapped
//! to 8-bit sRGB by a fixed curve, so the same file always gives the same
//! pixels.
use crate::limits::{memory_budget, validate_decode};
use crate::Format;
use image::{metadata::Orientation, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use std::io::{BufRead, Seek};
#[cfg(not(target_vendor = "apple"))]
use {image::DynamicImage, std::io::Cursor};

#[cfg(not(target_vendor = "apple"))]
const MAX_FRAMES: usize = 4096;

pub(crate) fn image_format(format: Format) -> Result<ImageFormat, String> {
    Ok(match format {
        Format::Png => ImageFormat::Png,
        Format::Jpeg => ImageFormat::Jpeg,
        #[cfg(not(target_vendor = "apple"))]
        Format::Gif => ImageFormat::Gif,
        #[cfg(not(target_vendor = "apple"))]
        Format::Bmp => ImageFormat::Bmp,
        Format::WebP => ImageFormat::WebP,
        #[cfg(not(target_vendor = "apple"))]
        Format::Tga => ImageFormat::Tga,
        #[cfg(not(target_vendor = "apple"))]
        Format::Ico => ImageFormat::Ico,
        #[cfg(not(target_vendor = "apple"))]
        Format::Exr => ImageFormat::OpenExr,
        #[cfg(not(target_vendor = "apple"))]
        Format::Hdr => ImageFormat::Hdr,
        _ => return Err("内部错误：格式不由位图解码器处理".into()),
    })
}

fn decoder<'a, R: BufRead + Seek + 'a>(
    input: R,
    format: Format,
) -> Result<impl ImageDecoder + 'a, String> {
    let mut reader = ImageReader::with_format(input, image_format(format)?);
    let mut limits = Limits::default();
    limits.max_alloc = Some(memory_budget() as u64);
    reader.limits(limits);
    reader
        .into_decoder()
        .map_err(|error| format!("无法读取图片：{error}"))
}

/// Stored pixel size and EXIF orientation, reading only the headers.
pub(crate) fn dimensions(
    input: impl BufRead + Seek,
    format: Format,
) -> Result<((u32, u32), Orientation), String> {
    let mut decoder = decoder(input, format)?;
    let size = decoder.dimensions();
    validate_decode(size.0, size.1)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((size, orientation))
}

/// Decode one still image to RGBA in stored orientation.
#[cfg(target_vendor = "apple")]
pub(crate) fn decode(data: &[u8], _: Format) -> Result<RgbaImage, String> {
    crate::system::decode_data(data)
}

#[cfg(not(target_vendor = "apple"))]
pub(crate) fn decode(data: &[u8], format: Format) -> Result<RgbaImage, String> {
    let decoder = decoder(Cursor::new(data), format)?;
    let (width, height) = decoder.dimensions();
    validate_decode(width, height)?;
    DynamicImage::from_decoder(decoder)
        .map(to_rgba8)
        .map_err(|error| format!("无法解码图片：{error}"))
}

/// 8-bit RGBA; float images are tone-mapped (see [`tone_map`]).
#[cfg(not(target_vendor = "apple"))]
fn to_rgba8(image: DynamicImage) -> RgbaImage {
    match image {
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            tone_map(&image.into_rgba32f())
        }
        image => image.into_rgba8(),
    }
}

/// Scene-linear light to display sRGB: the ACES filmic fit (Narkowicz 2015)
/// at its recommended fixed exposure of 0.6, then the sRGB transfer curve. A fixed curve (no
/// auto-exposure, no display query) keeps the result deterministic; true
/// HDR display is planned separately.
#[cfg(any(test, not(target_vendor = "apple")))]
pub(crate) fn tone_map(linear: &image::Rgba32FImage) -> RgbaImage {
    fn aces(x: f32) -> f32 {
        let x = if x.is_finite() { x.max(0.0) * 0.6 } else { 0.0 };
        ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
    }
    fn srgb(x: f32) -> u8 {
        let encoded = if x <= 0.003_130_8 {
            12.92 * x
        } else {
            1.055 * x.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0 + 0.5).clamp(0.0, 255.0) as u8
    }
    let mut output = RgbaImage::new(linear.width(), linear.height());
    for (target, source) in output.pixels_mut().zip(linear.pixels()) {
        let [r, g, b, a] = source.0;
        let alpha = if a.is_finite() {
            a.clamp(0.0, 1.0)
        } else {
            1.0
        };
        target.0 = [
            srgb(aces(r)),
            srgb(aces(g)),
            srgb(aces(b)),
            (alpha * 255.0 + 0.5) as u8,
        ];
    }
    output
}

#[cfg(not(target_vendor = "apple"))]
fn gif(data: &[u8]) -> Result<image::codecs::gif::GifDecoder<Cursor<&[u8]>>, String> {
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(data))
        .map_err(|error| format!("无法读取 GIF：{error}"))?;
    let (width, height) = decoder.dimensions();
    validate_decode(width, height)?;
    Ok(decoder)
}

/// Canvas size of each GIF frame.
#[cfg(not(target_vendor = "apple"))]
pub(crate) fn gif_frames(data: &[u8]) -> Result<Vec<(u32, u32)>, String> {
    use image::AnimationDecoder;
    let decoder = gif(data)?;
    let size = decoder.dimensions();
    let mut frames = Vec::new();
    for frame in decoder.into_frames() {
        frame.map_err(|error| error.to_string())?;
        frames.push(size);
        if frames.len() > MAX_FRAMES {
            return Err("多页文件超过 4096 项上限".into());
        }
    }
    Ok(frames)
}

/// Composited GIF frame `index`.
#[cfg(not(target_vendor = "apple"))]
pub(crate) fn gif_frame(data: &[u8], index: u32) -> Result<RgbaImage, String> {
    use image::AnimationDecoder;
    gif(data)?
        .into_frames()
        .nth(index as usize)
        .ok_or("找不到 GIF 帧")?
        .map(image::Frame::into_buffer)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_map_is_a_fixed_monotonic_curve() {
        let linear = image::Rgba32FImage::from_fn(5, 1, |x, _| {
            let value = [0.0, 0.18, 1.0, 16.0, f32::NAN][x as usize];
            image::Rgba([value, value, value, 1.0])
        });
        let mapped = tone_map(&linear);
        let levels: Vec<u8> = mapped.pixels().map(|pixel| pixel[0]).collect();
        assert_eq!(levels[0], 0);
        assert!(levels[1] < levels[2] && levels[2] < levels[3], "{levels:?}");
        assert!(levels[3] >= 250);
        assert_eq!(levels[4], 0, "non-finite samples are black");
        assert_eq!(tone_map(&linear), mapped);
    }
}
