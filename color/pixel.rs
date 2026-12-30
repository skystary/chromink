//! Colour management for decoded samples.
//!
//! Decoders hand over raw channel data; this module is the only place that
//! knows how to turn grayscale, RGB, CMYK or ICC-tagged samples into sRGB
//! RGBA. TIFF and JPEG 2000 share it, so colour conversion never lives inside
//! a format decoder.
use image::RgbaImage;
use moxcms::{ColorProfile, Layout, TransformOptions};

const CMYK_PROFILE: &[u8] = include_bytes!("assets/CGATS001Compat-v2-micro.icc");

/// Raw channel layout produced by a decoder, without alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Gray,
    Rgb,
    Cmyk,
}

fn pixels(width: u32, height: u32) -> usize {
    width.max(1) as usize * height.max(1) as usize
}

fn checked_len(samples: &[u8], expected: usize, what: &str) -> Result<(), String> {
    if samples.len() != expected {
        return Err(format!("{what}数据长度不正确"));
    }
    Ok(())
}

/// Convert interleaved samples to sRGB RGBA. `alpha` means the last channel is
/// opacity; CMYK samples are ink values where zero means no ink.
pub fn to_rgba8(
    samples: &[u8],
    width: u32,
    height: u32,
    space: Space,
    alpha: bool,
) -> Result<RgbaImage, String> {
    let count = pixels(width, height);
    let channels = match space {
        Space::Gray => 1,
        Space::Rgb => 3,
        Space::Cmyk => 4,
    };
    checked_len(samples, count * (channels + usize::from(alpha)), "图像")?;
    let (color, opacity) = split(samples, channels, alpha, count);
    let rgba = match space {
        Space::Gray => pack_gray(&color, opacity.as_deref(), width, height, count),
        Space::Rgb => pack_rgb(&color, opacity.as_deref(), width, height, count),
        Space::Cmyk => pack_rgb(
            &cmyk_to_rgb(&color, count)?,
            opacity.as_deref(),
            width,
            height,
            count,
        ),
    };
    Ok(rgba)
}

/// Convert samples described by an embedded ICC profile to sRGB RGBA.
pub fn icc_to_rgba8(
    profile: &[u8],
    samples: &[u8],
    width: u32,
    height: u32,
    channels: u8,
    alpha: bool,
) -> Result<RgbaImage, String> {
    let count = pixels(width, height);
    checked_len(
        samples,
        count * (channels as usize + usize::from(alpha)),
        "ICC 图像",
    )?;
    let (color, opacity) = split(samples, channels as usize, alpha, count);
    let (layout, output) = match channels {
        1 => (Layout::Gray, 1),
        3 => (Layout::Rgb, 3),
        4 => (Layout::Rgba, 3),
        other => return Err(format!("不支持的 ICC 通道数：{other}")),
    };
    let source = ColorProfile::new_from_slice(profile)
        .map_err(|error| format!("无法读取 ICC 色彩配置：{error}"))?;
    let target = ColorProfile::new_srgb();
    let transform = source
        .create_transform_8bit(
            layout,
            &target,
            layout_for(output),
            TransformOptions::default(),
        )
        .map_err(|error| format!("无法建立色彩转换：{error}"))?;
    let mut rgb = vec![0u8; count * output];
    transform
        .transform(&color, &mut rgb)
        .map_err(|error| format!("色彩转换失败：{error}"))?;
    Ok(if output == 1 {
        pack_gray(&rgb, opacity.as_deref(), width, height, count)
    } else {
        pack_rgb(&rgb, opacity.as_deref(), width, height, count)
    })
}

/// Convert CMYK ink samples to sRGB bytes.
pub fn cmyk_to_rgb(samples: &[u8], count: usize) -> Result<Vec<u8>, String> {
    checked_len(samples, count * 4, "CMYK ")?;
    let source = ColorProfile::new_from_slice(CMYK_PROFILE)
        .map_err(|error| format!("无法读取 CMYK 色彩配置：{error}"))?;
    let target = ColorProfile::new_srgb();
    let transform = source
        .create_transform_8bit(
            Layout::Rgba,
            &target,
            Layout::Rgb,
            TransformOptions::default(),
        )
        .map_err(|error| format!("无法建立 CMYK 色彩转换：{error}"))?;
    let mut rgb = vec![0u8; count * 3];
    transform
        .transform(samples, &mut rgb)
        .map_err(|error| format!("CMYK 色彩转换失败：{error}"))?;
    Ok(rgb)
}

fn layout_for(channels: usize) -> Layout {
    match channels {
        1 => Layout::Gray,
        4 => Layout::Rgba,
        _ => Layout::Rgb,
    }
}

fn split(samples: &[u8], channels: usize, alpha: bool, count: usize) -> (Vec<u8>, Option<Vec<u8>>) {
    if !alpha {
        return (samples.to_vec(), None);
    }
    let stride = channels + 1;
    let mut color = Vec::with_capacity(count * channels);
    let mut opacity = Vec::with_capacity(count);
    for pixel in samples.chunks_exact(stride) {
        color.extend_from_slice(&pixel[..channels]);
        opacity.push(pixel[channels]);
    }
    (color, Some(opacity))
}

fn pack_gray(
    gray: &[u8],
    alpha: Option<&[u8]>,
    width: u32,
    height: u32,
    count: usize,
) -> RgbaImage {
    let mut rgba = Vec::with_capacity(count * 4);
    for (index, value) in gray.iter().copied().enumerate() {
        let opacity = alpha.map_or(255, |values| values[index]);
        rgba.extend_from_slice(&[value, value, value, opacity]);
    }
    RgbaImage::from_raw(width.max(1), height.max(1), rgba).expect("length checked")
}

fn pack_rgb(rgb: &[u8], alpha: Option<&[u8]>, width: u32, height: u32, count: usize) -> RgbaImage {
    let mut rgba = Vec::with_capacity(count * 4);
    for (index, pixel) in rgb.as_chunks::<3>().0.iter().enumerate() {
        let opacity = alpha.map_or(255, |values| values[index]);
        rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], opacity]);
    }
    RgbaImage::from_raw(width.max(1), height.max(1), rgba).expect("length checked")
}
