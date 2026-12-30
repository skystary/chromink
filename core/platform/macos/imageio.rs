//! ImageIO bridge shared by exports, CAD rendering and PDF stream filters.
#![cfg(target_vendor = "apple")]
use std::ffi::c_void;
type Data = *const c_void;
extern "C" {
    fn ink_encode(p: *const u8, w: usize, h: usize, q: i32, icc: *const u8, n: usize) -> Data;
    fn ink_pdf_pixels(
        p: *const u8,
        n: usize,
        w: *mut usize,
        h: *mut usize,
        channels: *mut i32,
    ) -> Data;
    fn CFDataGetLength(data: Data) -> isize;
    fn CFDataGetBytePtr(data: Data) -> *const u8;
    fn CFRelease(data: Data);
}
unsafe fn take(data: Data) -> Option<Vec<u8>> {
    if data.is_null() {
        return None;
    }
    let len = CFDataGetLength(data);
    let result = (len > 0)
        .then(|| std::slice::from_raw_parts(CFDataGetBytePtr(data), len as usize).to_vec());
    CFRelease(data);
    result
}
pub enum Format {
    Png,
    PremultipliedPng,
    Jpeg(u8),
}
pub fn encode(
    bytes: &[u8],
    width: u32,
    height: u32,
    format: Format,
    icc: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let q = match format {
        Format::Png => 0,
        Format::PremultipliedPng => -1,
        Format::Jpeg(q) => q.clamp(1, 100) as i32,
    };
    let (w, h) = (width as usize, height as usize);
    if w == 0
        || h == 0
        || w.checked_mul(h)
            .and_then(|v| v.checked_mul(if q > 0 { 3 } else { 4 }))
            != Some(bytes.len())
    {
        return Err("图像尺寸无效".into());
    }
    let profile = icc.unwrap_or_default();
    // All slices remain live through the synchronous ImageIO call.
    unsafe {
        take(ink_encode(
            bytes.as_ptr(),
            w,
            h,
            q,
            profile.as_ptr(),
            profile.len(),
        ))
    }
    .ok_or_else(|| "ImageIO 编码失败".into())
}
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub pixels: Vec<u8>,
    pub alpha: Option<Vec<u8>>,
}
pub fn pdf_pixels(bytes: &[u8]) -> Option<Bitmap> {
    let (mut w, mut h, mut c) = (0, 0, 0);
    let mut pixels = unsafe {
        take(ink_pdf_pixels(
            bytes.as_ptr(),
            bytes.len(),
            &mut w,
            &mut h,
            &mut c,
        ))
    }?;
    let mut alpha = None;
    if c == 3 {
        let mut mask = Vec::with_capacity(w * h);
        for i in 0..w * h {
            let a = pixels[i * 4 + 3] as u32;
            mask.push(a as u8);
            for k in 0..3 {
                pixels[i * 3 + k] =
                    ((pixels[i * 4 + k] as u32 * 255 + a / 2) / a.max(1)).min(255) as u8;
            }
        }
        pixels.truncate(w * h * 3);
        if mask.iter().any(|&a| a != 255) {
            alpha = Some(mask);
        }
    }
    Some(Bitmap {
        width: w.try_into().ok()?,
        height: h.try_into().ok()?,
        channels: c as u8,
        pixels,
        alpha,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_mismatched_buffers_before_calling_core_graphics() {
        for (size, format) in [
            (3, Format::Png),
            (5, Format::PremultipliedPng),
            (2, Format::Jpeg(90)),
            (4, Format::Jpeg(90)),
        ] {
            assert!(encode(&[0; 5][..size], 1, 1, format, None).is_err());
        }
        assert!(encode(&[], 0, 0, Format::Jpeg(90), None).is_err());
        assert!(pdf_pixels(b"invalid image").is_none());
    }
    #[test]
    fn jpeg_stream_keeps_dimensions_and_channels() {
        let bytes = encode(&[255, 0, 0, 255, 0, 0], 2, 1, Format::Jpeg(100), None).unwrap();
        let image = pdf_pixels(&bytes).unwrap();
        assert_eq!((image.width, image.height, image.channels), (2, 1, 3));
        assert_eq!(image.pixels.len(), 6);
        assert!(image.pixels[0] > 240 && image.pixels[1] < 15);
        assert!(image.alpha.is_none());
    }
}
