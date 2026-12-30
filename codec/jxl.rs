//! JPEG XL through jxl-oxide, converted to sRGB (moxcms for ICC-tagged
//! images). The decoder applies the stored orientation, so items are
//! reported upright. Animations show their first frame.
use crate::limits::{memory_budget, validate_decode, Cancel};
use image::RgbaImage;
use jxl_oxide::{AllocTracker, EnumColourEncoding, JxlImage, RenderingIntent};

fn open(data: &[u8]) -> Result<JxlImage, String> {
    let image = JxlImage::builder()
        .alloc_tracker(AllocTracker::with_limit(memory_budget()))
        .read(std::io::Cursor::new(data))
        .map_err(|error| format!("无法读取 JPEG XL：{error}"))?;
    validate_decode(image.width(), image.height())?;
    Ok(image)
}

pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32), String> {
    let image = open(data)?;
    Ok((image.width(), image.height()))
}

pub(crate) fn decode(data: &[u8], control: &dyn Cancel) -> Result<RgbaImage, String> {
    let mut image = open(data)?;
    image.set_cms(jxl_oxide::Moxcms);
    image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    control.check()?;
    let render = image
        .render_frame(0)
        .map_err(|error| format!("无法解码 JPEG XL：{error}"))?;
    let mut stream = render.stream();
    let (width, height, channels) = (stream.width(), stream.height(), stream.channels() as usize);
    let mut samples = vec![0u8; width as usize * height as usize * channels];
    stream.write_to_buffer(&mut samples);
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for pixel in samples.chunks_exact(channels) {
        rgba.extend_from_slice(&match *pixel {
            [gray] => [gray, gray, gray, 255],
            [gray, alpha] => [gray, gray, gray, alpha],
            [r, g, b] => [r, g, b, 255],
            [r, g, b, alpha, ..] => [r, g, b, alpha],
            [] => unreachable!("chunks are never empty"),
        });
    }
    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "JPEG XL 尺寸无效".into())
}
