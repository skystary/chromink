//! JBIG2 bi-level files. Multi-page files expose one frame per page; the PDF
//! reader uses the same decoder for embedded JBIG2 streams.
use crate::limits::validate_decode;
use hayro_jbig2::{DecodeSettings, Decoder as Jbig2Decoder, File};
use image::RgbaImage;

fn file(data: &[u8]) -> Result<File<'_>, String> {
    let file = File::new(data, &DecodeSettings::default())
        .map_err(|error| format!("无法读取 JBIG2：{error}"))?;
    if file.page_count() == 0 {
        return Err("JBIG2 文件没有页面".into());
    }
    Ok(file)
}

/// Size of every page.
pub(crate) fn dimensions(data: &[u8]) -> Result<Vec<(u32, u32)>, String> {
    let file = file(data)?;
    file.pages()
        .map(|page| {
            validate_decode(page.width(), page.height())?;
            Ok((page.width(), page.height()))
        })
        .collect()
}

pub(crate) fn decode(data: &[u8], index: u32) -> Result<RgbaImage, String> {
    let file = file(data)?;
    let page = file.page(index as usize).ok_or("找不到 JBIG2 页面")?;
    let (width, height) = (page.width(), page.height());
    validate_decode(width, height)?;
    let mut bitmap = Bitmap {
        pixels: Vec::with_capacity(width as usize * height as usize),
    };
    page.decode(&mut bitmap)
        .map_err(|error| format!("JBIG2 解码失败：{error}"))?;
    if bitmap.pixels.len() != width as usize * height as usize {
        return Err("JBIG2 像素数量不正确".into());
    }
    let mut rgba = Vec::with_capacity(bitmap.pixels.len() * 4);
    for black in bitmap.pixels {
        rgba.extend_from_slice(if black {
            &[0, 0, 0, 255]
        } else {
            &[255, 255, 255, 255]
        });
    }
    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "JBIG2 图像尺寸无效".into())
}

struct Bitmap {
    pixels: Vec<bool>,
}

impl Jbig2Decoder for Bitmap {
    fn push_pixel(&mut self, black: bool) {
        self.pixels.push(black);
    }

    fn push_pixel_chunk(&mut self, black: bool, chunk_count: u32) {
        self.pixels
            .extend(std::iter::repeat_n(black, chunk_count as usize * 8));
    }

    fn next_line(&mut self) {}
}
