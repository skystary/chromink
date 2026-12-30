//! Multi-page TIFF. Every page keeps its own pixel size; pixels are returned
//! as stored and the `Orientation` tag is reported separately.
use crate::limits::{memory_budget, validate_decode};
use ::tiff::{
    decoder::{Decoder, DecodingResult, Limits},
    tags::Tag,
    ColorType,
};
use image::{metadata::Orientation, RgbaImage};
use std::io::Cursor;

const MAX_PAGES: usize = 4096;

fn decoder(data: &[u8]) -> Result<Decoder<Cursor<&[u8]>>, String> {
    let mut limits = Limits::default();
    limits.decoding_buffer_size = memory_budget();
    limits.intermediate_buffer_size = memory_budget();
    Decoder::new(Cursor::new(data))
        .map(|decoder| decoder.with_limits(limits))
        .map_err(|error| format!("无法读取 TIFF：{error}"))
}

fn orientation(decoder: &mut Decoder<Cursor<&[u8]>>) -> Orientation {
    decoder
        .get_tag_u32(Tag::Orientation)
        .ok()
        .and_then(|value| u8::try_from(value).ok())
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms)
}

/// Stored size and orientation of every page.
pub(crate) fn dimensions(data: &[u8]) -> Result<Vec<chromink_platform::Frame>, String> {
    let mut decoder = decoder(data)?;
    let mut pages = Vec::new();
    loop {
        let size = decoder.dimensions().map_err(|error| error.to_string())?;
        validate_decode(size.0, size.1)?;
        pages.push((size, orientation(&mut decoder)));
        if pages.len() > MAX_PAGES {
            return Err("多页文件超过 4096 项上限".into());
        }
        if !decoder.more_images() {
            return Ok(pages);
        }
        decoder.next_image().map_err(|error| error.to_string())?;
    }
}

/// Declared palette size when every page is indexed.
pub(crate) fn palette_colors(data: &[u8]) -> Option<u32> {
    let mut decoder = decoder(data).ok()?;
    let mut count = 0;
    loop {
        // A non-indexed page means the shared source has no palette limit.
        let map = decoder.get_tag_u16_vec(Tag::ColorMap).ok()?;
        if map.is_empty() || map.len() % 3 != 0 {
            return None;
        }
        count = count.max((map.len() / 3) as u32);
        if !decoder.more_images() {
            return Some(count);
        }
        decoder.next_image().ok()?;
    }
}

/// Decode page `index` to RGBA in stored orientation.
pub(crate) fn decode(data: &[u8], index: u32) -> Result<RgbaImage, String> {
    let mut decoder = decoder(data)?;
    for _ in 0..index {
        decoder.next_image().map_err(|error| error.to_string())?;
    }
    let (w, h) = decoder.dimensions().map_err(|error| error.to_string())?;
    validate_decode(w, h)?;
    let color = decoder.colortype().map_err(|error| error.to_string())?;
    let reverse = decoder.get_tag_u32(Tag::FillOrder).unwrap_or(1) == 2;
    let result = decoder
        .read_image()
        .map_err(|error| format!("TIFF 解码失败：{error}"))?;
    let pixels = w as usize * h as usize;
    let rgba = match color {
        ColorType::Gray(bits @ (1 | 2 | 4)) => {
            // Sub-byte rows arrive packed; WhiteIsZero is already inverted.
            let DecodingResult::U8(packed) = result else {
                return Err("TIFF 像素数据类型无效".into());
            };
            let max = (1u16 << bits) - 1;
            let mut rgba = Vec::with_capacity(pixels * 4);
            for value in unpack(&packed, w as usize, h as usize, bits, reverse)? {
                let gray = (u16::from(value) * 255 / max) as u8;
                rgba.extend_from_slice(&[gray, gray, gray, 255]);
            }
            rgba
        }
        _ => {
            let samples = to_u8(result)?;
            interleaved_to_rgba(&samples, color, pixels)?
        }
    };
    RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "TIFF 像素格式无效".into())
}

fn to_u8(result: DecodingResult) -> Result<Vec<u8>, String> {
    Ok(match result {
        DecodingResult::U8(values) => values,
        DecodingResult::U16(values) => values.into_iter().map(|value| (value >> 8) as u8).collect(),
        DecodingResult::F32(values) => values
            .into_iter()
            .map(|value| (value.clamp(0., 1.) * 255.).round() as u8)
            .collect(),
        _ => return Err("暂不支持此 TIFF 像素数据类型".into()),
    })
}

/// Unpack byte-aligned rows of `bits`-wide samples.
fn unpack(packed: &[u8], w: usize, h: usize, bits: u8, reverse: bool) -> Result<Vec<u8>, String> {
    let bits = bits as usize;
    let pitch = (w * bits).div_ceil(8);
    if packed.len() < pitch * h {
        return Err("TIFF 像素长度不正确".into());
    }
    let mask = ((1u16 << bits) - 1) as u8;
    let mut values = Vec::with_capacity(w * h);
    for row in packed.chunks_exact(pitch).take(h) {
        for x in 0..w {
            let bit = x * bits;
            let byte = if reverse {
                row[bit / 8].reverse_bits()
            } else {
                row[bit / 8]
            };
            values.push((byte >> (8 - bits - bit % 8)) & mask);
        }
    }
    Ok(values)
}

fn interleaved_to_rgba(samples: &[u8], color: ColorType, pixels: usize) -> Result<Vec<u8>, String> {
    let channels = match color {
        ColorType::Gray(_) => 1,
        ColorType::GrayA(_) => 2,
        ColorType::RGB(_) => 3,
        ColorType::RGBA(_) | ColorType::CMYK(_) => 4,
        ColorType::CMYKA(_) => 5,
        _ => return Err("暂不支持此 TIFF 色彩格式".into()),
    };
    if samples.len() != pixels * channels {
        return Err("TIFF 像素长度不正确".into());
    }
    if let ColorType::CMYK(_) | ColorType::CMYKA(_) = color {
        // TIFF stores separated ink inverted; flip before the shared colour
        // transform.
        let mut ink = Vec::with_capacity(pixels * 4);
        for pixel in samples.chunks_exact(channels) {
            ink.extend(pixel[..4].iter().map(|value| 255 - value));
        }
        let rgb = chromink_color::pixel::cmyk_to_rgb(&ink, pixels)?;
        let mut rgba = Vec::with_capacity(pixels * 4);
        for (index, pixel) in rgb.as_chunks::<3>().0.iter().enumerate() {
            let alpha = if channels == 5 {
                samples[index * 5 + 4]
            } else {
                255
            };
            rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], alpha]);
        }
        return Ok(rgba);
    }
    let mut rgba = Vec::with_capacity(pixels * 4);
    for p in samples.chunks_exact(channels) {
        rgba.extend_from_slice(&match channels {
            1 => [p[0], p[0], p[0], 255],
            2 => [p[0], p[0], p[0], p[1]],
            3 => [p[0], p[1], p[2], 255],
            _ => [p[0], p[1], p[2], p[3]],
        });
    }
    Ok(rgba)
}
