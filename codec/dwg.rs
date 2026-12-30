//! DWG: the preview image AutoCAD stores in the file is shown first; the
//! drawing itself is rendered only on request ([`decode_detail`]), by
//! LibreDWG (through uncad) and iron-render-cad on white paper at a fixed
//! 4096-pixel long edge with 2-pixel lines, so the same drawing always gives
//! the same picture. Model space is shown; entities the renderer does not
//! support are left out. Without the `dwg` feature only the stored preview
//! is available.
use image::RgbaImage;

/// Starts the preview section of every DWG from R13 on.
const SENTINEL: [u8; 16] = [
    0x1f, 0x25, 0x6d, 0x07, 0xd4, 0x36, 0x28, 0x28, 0x9d, 0x57, 0xca, 0x3f, 0x9d, 0x44, 0x10, 0x2b,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stored {
    /// A DIB: BITMAPINFOHEADER, palette and pixels, without a file header.
    Bmp,
    Png,
}

/// The stored preview image: its kind and bytes. WMF previews (old files)
/// are not used.
fn stored(data: &[u8]) -> Option<(Stored, &[u8])> {
    let u32_at = |at: usize| {
        data.get(at..at + 4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()) as usize)
    };
    // The header names the section; files that move it are searched.
    let seeker = u32_at(0x0d)?;
    let start = if data.get(seeker..seeker + 16) == Some(&SENTINEL[..]) {
        seeker
    } else {
        data.windows(16).position(|window| window == SENTINEL)?
    };
    let count = usize::from(*data.get(start + 20)?);
    let mut best = None;
    for entry in 0..count {
        let at = start + 21 + entry * 9;
        let code = *data.get(at)?;
        let (offset, size) = (u32_at(at + 1)?, u32_at(at + 5)?);
        let bytes = data.get(offset..offset.checked_add(size)?)?;
        let kind = match code {
            2 if bytes.len() > 40 && bytes[..4] == 40u32.to_le_bytes() => Stored::Bmp,
            6 if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Stored::Png,
            _ => continue,
        };
        // PNG previews (2013 and later) are sharper than the BMP beside them.
        if best.is_none() || kind == Stored::Png {
            best = Some((kind, bytes));
        }
    }
    best
}

/// A DIB as a complete BMP file.
fn bmp_file(dib: &[u8]) -> Vec<u8> {
    let bits = u16::from_le_bytes([dib[14], dib[15]]);
    let used = u32::from_le_bytes(dib[32..36].try_into().unwrap());
    let palette = match (bits, used) {
        (1..=8, 0) => 4usize << bits,
        (1..=8, used) => used as usize * 4,
        _ => 0,
    };
    let offset = 14 + 40 + palette;
    let mut file = Vec::with_capacity(14 + dib.len());
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&(offset as u32).to_le_bytes());
    file.extend_from_slice(dib);
    file
}

fn decode_stored((kind, bytes): (Stored, &[u8])) -> Result<RgbaImage, String> {
    match kind {
        Stored::Png => crate::raster::decode(bytes, crate::Format::Png),
        #[cfg(target_vendor = "apple")]
        Stored::Bmp => crate::system::decode_data(&bmp_file(bytes)),
        #[cfg(not(target_vendor = "apple"))]
        Stored::Bmp => crate::raster::decode(&bmp_file(bytes), crate::Format::Bmp),
    }
}

/// Size of what [`decode`] shows, and whether it is only the stored preview
/// (so [`decode_detail`] has more to show).
pub(crate) fn dimensions(data: &[u8]) -> Result<((u32, u32), bool), String> {
    match stored(data).map(decode_stored) {
        Some(Ok(preview)) => Ok((preview.dimensions(), cfg!(feature = "dwg"))),
        _ => render::dimensions(data).map(|size| (size, false)),
    }
}

/// The stored preview, or the rendered drawing when the file has none.
pub(crate) fn decode(data: &[u8]) -> Result<RgbaImage, String> {
    match stored(data).map(decode_stored) {
        Some(Ok(preview)) => Ok(preview),
        _ => render::decode(data),
    }
}

/// The drawing rendered from its contents.
pub(crate) fn decode_detail(data: &[u8]) -> Result<RgbaImage, String> {
    render::decode(data)
}

#[cfg(feature = "dwg")]
mod render {
    use super::*;
    use crate::limits::validate_decode;
    use iron_render_cad::{PngSize, ToPngOptions};
    use std::sync::{Arc, Mutex};

    const LONG_EDGE: u32 = 4096;

    /// A rendering made only for its size (files without a preview), kept
    /// until the same bytes are decoded so the drawing renders once.
    static LISTED: Mutex<Option<(Vec<u8>, Arc<RgbaImage>)>> = Mutex::new(None);

    fn render(data: &[u8], keep: bool) -> Result<Arc<RgbaImage>, String> {
        if let Ok(mut listed) = LISTED.lock() {
            if listed.as_ref().is_some_and(|(bytes, _)| bytes == data) {
                let (_, image) =
                    if keep { listed.clone() } else { listed.take() }.expect("checked above");
                return Ok(image);
            }
        }
        let drawing = uncad::parse_bytes(data, uncad::Format::Dwg)
            .map_err(|error| format!("无法读取 DWG：{error}"))?;
        let options = ToPngOptions {
            size: PngSize::FitLongEdge(LONG_EDGE),
            stroke_px: Some(2.0),
            ..ToPngOptions::default()
        };
        let rendered = iron_render_cad::to_png(&drawing, options)
            .map_err(|error| format!("无法绘制 DWG：{error}"))?;
        let image = Arc::new(crate::raster::decode(&rendered.png, crate::Format::Png)?);
        validate_decode(image.width(), image.height())?;
        if keep {
            if let Ok(mut listed) = LISTED.lock() {
                *listed = Some((data.to_vec(), image.clone()));
            }
        }
        Ok(image)
    }

    pub(super) fn dimensions(data: &[u8]) -> Result<(u32, u32), String> {
        render(data, true).map(|image| image.dimensions())
    }

    pub(super) fn decode(data: &[u8]) -> Result<RgbaImage, String> {
        render(data, false).map(Arc::unwrap_or_clone)
    }
}

#[cfg(not(feature = "dwg"))]
mod render {
    use super::*;

    const MISSING: &str = "此版本只显示 DWG 内存储的预览图，而该文件没有";

    pub(super) fn dimensions(_: &[u8]) -> Result<(u32, u32), String> {
        Err(MISSING.into())
    }

    pub(super) fn decode(_: &[u8]) -> Result<RgbaImage, String> {
        Err(MISSING.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DWG-like file whose preview section holds `image` with `code`.
    fn with_preview(code: u8, image: &[u8]) -> Vec<u8> {
        let mut file = b"AC1032".to_vec();
        file.resize(0x40, 0);
        file[0x0d..0x11].copy_from_slice(&0x40u32.to_le_bytes());
        file.extend_from_slice(&SENTINEL);
        file.extend_from_slice(&0u32.to_le_bytes());
        file.push(1);
        let offset = (file.len() + 9) as u32;
        file.push(code);
        file.extend_from_slice(&offset.to_le_bytes());
        file.extend_from_slice(&(image.len() as u32).to_le_bytes());
        file.extend_from_slice(image);
        file
    }

    #[test]
    fn reads_the_stored_png_and_bmp_previews() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(6, 3, image::Rgba([10, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let file = with_preview(6, &png);
        assert_eq!(dimensions(&file).unwrap(), ((6, 3), cfg!(feature = "dwg")));
        assert_eq!(decode(&file).unwrap().get_pixel(5, 2).0, [10, 20, 30, 255]);

        // 2×1, 24-bit, bottom-up: red then green (stored BGR).
        let mut dib = Vec::new();
        for value in [40u32, 2, 1] {
            dib.extend_from_slice(&value.to_le_bytes());
        }
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&24u16.to_le_bytes());
        dib.extend_from_slice(&[0; 24]);
        dib.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        let image = decode(&with_preview(2, &dib)).unwrap();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [0, 255, 0, 255]);
    }
}
