//! JPEG 2000 images: JP2 containers and raw codestreams. PDF's JPXDecode
//! filter uses the same decoder.
use crate::limits::{validate_decode, Cancel};
use chromink_color::pixel::{self, Space};
use hayro_jpeg2000::{ColorSpace, DecodeSettings, DecoderContext, Image};
use image::RgbaImage;

fn image(data: &[u8]) -> Result<Image<'_>, String> {
    let image = Image::new(data, &DecodeSettings::default())
        .map_err(|error| format!("无法读取 JPEG 2000：{error}"))?;
    validate_decode(image.width(), image.height())?;
    Ok(image)
}

pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32), String> {
    let image = image(data)?;
    Ok((image.width(), image.height()))
}

pub(crate) fn decode(data: &[u8], control: &dyn Cancel) -> Result<RgbaImage, String> {
    let image = image(data)?;
    let (width, height) = (image.width(), image.height());
    control.check()?;
    let mut context = DecoderContext::default();
    let samples = image
        .decode(&mut context)
        .map_err(|error| format!("JPEG 2000 解码失败：{error}"))?
        .data_u8();
    let alpha = image.has_alpha();
    let rgba = match image.color_space() {
        ColorSpace::Gray => pixel::to_rgba8(&samples, width, height, Space::Gray, alpha),
        ColorSpace::RGB => pixel::to_rgba8(&samples, width, height, Space::Rgb, alpha),
        ColorSpace::CMYK => pixel::to_rgba8(&samples, width, height, Space::Cmyk, alpha),
        ColorSpace::Icc {
            profile,
            num_channels,
        } => pixel::icc_to_rgba8(profile, &samples, width, height, *num_channels, alpha),
        ColorSpace::Unknown { num_channels } if *num_channels == 3 => {
            pixel::to_rgba8(&samples, width, height, Space::Rgb, alpha)
        }
        ColorSpace::Unknown { num_channels } => {
            Err(format!("不支持的 JPEG 2000 通道数：{num_channels}"))
        }
    }?;
    control.check()?;
    Ok(rgba)
}
