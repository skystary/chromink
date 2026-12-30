use image::RgbaImage;

pub fn apply(
    source: &RgbaImage,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<RgbaImage, String> {
    let sw = source.width() as f64;
    let sh = source.height() as f64;
    let x = x.round().clamp(0.0, sw) as u32;
    let y = y.round().clamp(0.0, sh) as u32;
    let width = (width.round().max(1.0) as u32).min(source.width().saturating_sub(x));
    let height = (height.round().max(1.0) as u32).min(source.height().saturating_sub(y));
    if width == 0 || height == 0 {
        return Err("裁剪区域为空".into());
    }
    Ok(image::imageops::crop_imm(source, x, y, width, height).to_image())
}
