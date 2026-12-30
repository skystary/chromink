//! AVIF: the container is read by avif-parse, the AV1 colour and alpha items
//! are decoded by rav1d, and YUV is converted to RGB here (BT.601, BT.709 or
//! BT.2020 matrix and range from the sequence header). Pixels are returned
//! as stored; `irot`/`imir` transforms are not applied yet.
use crate::limits::{validate_decode, Cancel, MAX_PIXELS};
use image::RgbaImage;
use rav1d::include::dav1d::{
    data::Dav1dData,
    dav1d::{Dav1dContext, Dav1dSettings},
    headers::{
        DAV1D_MC_BT2020_CL, DAV1D_MC_BT2020_NCL, DAV1D_MC_BT709, DAV1D_MC_IDENTITY,
        DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422,
    },
    picture::Dav1dPicture,
};
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture,
    dav1d_open, dav1d_picture_unref, dav1d_send_data,
};
use std::{mem::MaybeUninit, ptr::NonNull};

fn container(data: &[u8]) -> Result<avif_parse::AvifData, String> {
    avif_parse::read_avif(&mut std::io::Cursor::new(data))
        .map_err(|error| format!("无法读取 AVIF：{error}"))
}

pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32), String> {
    let metadata = container(data)?
        .primary_item_metadata()
        .map_err(|error| format!("无法读取 AVIF：{error}"))?;
    let size = (
        metadata.max_frame_width.get(),
        metadata.max_frame_height.get(),
    );
    validate_decode(size.0, size.1)?;
    Ok(size)
}

/// One decoded AV1 picture, copied out of the decoder.
struct Picture {
    width: usize,
    height: usize,
    bits: u32,
    /// Chroma subsampling shifts; `None` for monochrome.
    chroma: Option<(usize, usize)>,
    /// Samples per plane, row-major at each plane's own size.
    planes: [Vec<u16>; 3],
    matrix: u32,
    full_range: bool,
}

impl Picture {
    fn sample(&self, plane: usize, x: usize, y: usize) -> u16 {
        let (sx, sy) = if plane == 0 {
            (0, 0)
        } else {
            self.chroma.unwrap_or((0, 0))
        };
        let width = (self.width + (1 << sx) - 1) >> sx;
        self.planes[plane][(y >> sy) * width + (x >> sx)]
    }
}

struct Context(Option<Dav1dContext>);

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the context came from `dav1d_open` and is closed once.
        unsafe { dav1d_close(NonNull::new(&mut self.0)) };
    }
}

fn failed(code: i32) -> String {
    format!("无法解码 AVIF：AV1 解码错误 {code}")
}

/// Decode one AV1 item (a complete OBU stream) to its planes.
fn decode_av1(obu: &[u8], control: &dyn Cancel) -> Result<Picture, String> {
    const EAGAIN: i32 = -libc::EAGAIN;
    // SAFETY: every pointer passed below points to a live local of the type
    // the C-compatible API expects; the context, data and picture are each
    // released exactly once.
    unsafe {
        let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
        dav1d_default_settings(NonNull::new_unchecked(settings.as_mut_ptr()));
        let mut settings = settings.assume_init();
        settings.max_frame_delay = 1;
        settings.frame_size_limit = MAX_PIXELS as u32;
        let mut context = Context(None);
        let result = dav1d_open(NonNull::new(&mut context.0), NonNull::new(&mut settings));
        if result.0 < 0 {
            return Err(failed(result.0));
        }
        let mut data = Dav1dData::default();
        let buffer = dav1d_data_create(NonNull::new(&mut data), obu.len());
        if buffer.is_null() {
            return Err("无法解码 AVIF：内存不足".into());
        }
        std::ptr::copy_nonoverlapping(obu.as_ptr(), buffer, obu.len());
        let mut picture = Dav1dPicture::default();
        let mut idle = 0;
        let outcome = loop {
            if data.sz > 0 {
                let sent = dav1d_send_data(context.0, NonNull::new(&mut data));
                if sent.0 < 0 && sent.0 != EAGAIN {
                    break Err(failed(sent.0));
                }
            }
            let got = dav1d_get_picture(context.0, NonNull::new(&mut picture));
            if got.0 == 0 {
                break Ok(());
            }
            if got.0 != EAGAIN {
                break Err(failed(got.0));
            }
            if let Err(error) = control.check() {
                break Err(error);
            }
            if data.sz == 0 {
                idle += 1;
                if idle > 64 {
                    break Err("无法解码 AVIF：没有图像帧".into());
                }
            }
        };
        dav1d_data_unref(NonNull::new(&mut data));
        outcome?;
        let copied = copy_picture(&picture);
        dav1d_picture_unref(NonNull::new(&mut picture));
        copied
    }
}

/// # Safety
/// `picture` must be a picture returned by `dav1d_get_picture`.
unsafe fn copy_picture(picture: &Dav1dPicture) -> Result<Picture, String> {
    let (width, height) = (picture.p.w.max(0) as usize, picture.p.h.max(0) as usize);
    validate_decode(width as u32, height as u32)?;
    let chroma = match picture.p.layout {
        DAV1D_PIXEL_LAYOUT_I400 => None,
        DAV1D_PIXEL_LAYOUT_I420 => Some((1, 1)),
        DAV1D_PIXEL_LAYOUT_I422 => Some((1, 0)),
        _ => Some((0, 0)),
    };
    let bits = picture.p.bpc as u32;
    let wide = bits > 8;
    let (matrix, full_range) = picture
        .seq_hdr
        .map(|header| {
            // SAFETY: the header lives as long as the picture.
            let header = unsafe { header.as_ref() };
            (header.mtrx, header.color_range != 0)
        })
        .unwrap_or((2, false));
    let mut planes: [Vec<u16>; 3] = Default::default();
    let count = if chroma.is_some() { 3 } else { 1 };
    for (index, plane) in planes.iter_mut().enumerate().take(count) {
        let (sx, sy) = if index == 0 {
            (0, 0)
        } else {
            chroma.unwrap_or((0, 0))
        };
        let plane_width = (width + (1 << sx) - 1) >> sx;
        let plane_height = (height + (1 << sy) - 1) >> sy;
        let stride = picture.stride[usize::from(index > 0)];
        let base = picture.data[index].ok_or("无法解码 AVIF：缺少平面")?;
        plane.reserve_exact(plane_width * plane_height);
        for row in 0..plane_height {
            // SAFETY: rav1d guarantees `plane_height` rows of `stride` bytes
            // holding at least `plane_width` samples each.
            let start = unsafe { base.as_ptr().cast::<u8>().offset(row as isize * stride) };
            if wide {
                let samples =
                    unsafe { std::slice::from_raw_parts(start.cast::<u16>(), plane_width) };
                plane.extend_from_slice(samples);
            } else {
                let samples = unsafe { std::slice::from_raw_parts(start, plane_width) };
                plane.extend(samples.iter().map(|&sample| u16::from(sample)));
            }
        }
    }
    Ok(Picture {
        width,
        height,
        bits,
        chroma,
        planes,
        matrix,
        full_range,
    })
}

/// Normalise a sample to 0–1 (luma/alpha) or −0.5–0.5 (chroma).
fn normalise(sample: u16, bits: u32, full_range: bool, chroma: bool) -> f32 {
    let scale = (1u32 << (bits - 8)) as f32;
    let sample = f32::from(sample);
    match (full_range, chroma) {
        (true, false) => sample / ((1u32 << bits) - 1) as f32,
        (true, true) => (sample - (1u32 << (bits - 1)) as f32) / ((1u32 << bits) - 1) as f32,
        (false, false) => (sample - 16.0 * scale) / (219.0 * scale),
        (false, true) => (sample - 128.0 * scale) / (224.0 * scale),
    }
}

fn to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn to_rgba(picture: &Picture, alpha: Option<&Picture>, premultiplied: bool) -> RgbaImage {
    let (kr, kb) = match picture.matrix {
        DAV1D_MC_BT709 => (0.2126, 0.0722),
        DAV1D_MC_BT2020_NCL | DAV1D_MC_BT2020_CL => (0.2627, 0.0593),
        _ => (0.299, 0.114),
    };
    let (bits, full) = (picture.bits, picture.full_range);
    RgbaImage::from_fn(picture.width as u32, picture.height as u32, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let luma = normalise(picture.sample(0, x, y), bits, full, false);
        let (r, g, b) = if picture.chroma.is_none() {
            (luma, luma, luma)
        } else if picture.matrix == DAV1D_MC_IDENTITY {
            // GBR stored as Y = G, U = B, V = R.
            let blue = normalise(picture.sample(1, x, y), bits, full, false);
            let red = normalise(picture.sample(2, x, y), bits, full, false);
            (red, luma, blue)
        } else {
            let cb = normalise(picture.sample(1, x, y), bits, full, true);
            let cr = normalise(picture.sample(2, x, y), bits, full, true);
            let red = luma + 2.0 * (1.0 - kr) * cr;
            let blue = luma + 2.0 * (1.0 - kb) * cb;
            let green = (luma - kr * red - kb * blue) / (1.0 - kr - kb);
            (red, green, blue)
        };
        let a = alpha
            .filter(|alpha| x < alpha.width && y < alpha.height)
            .map_or(1.0, |alpha| {
                normalise(alpha.sample(0, x, y), alpha.bits, alpha.full_range, false)
                    .clamp(0.0, 1.0)
            });
        let (r, g, b) = if premultiplied && a > 0.0 {
            (r / a, g / a, b / a)
        } else {
            (r, g, b)
        };
        image::Rgba([to_u8(r), to_u8(g), to_u8(b), to_u8(a)])
    })
}

pub(crate) fn decode(data: &[u8], control: &dyn Cancel) -> Result<RgbaImage, String> {
    let avif = container(data)?;
    let color = decode_av1(&avif.primary_item, control)?;
    let alpha = match avif.alpha_item.as_deref() {
        Some(item) => Some(decode_av1(item, control)?),
        None => None,
    };
    control.check()?;
    Ok(to_rgba(&color, alpha.as_ref(), avif.premultiplied_alpha))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(matrix: u32, full_range: bool, yuv: [u16; 3]) -> Picture {
        Picture {
            width: 2,
            height: 2,
            bits: 8,
            chroma: Some((1, 1)),
            planes: [vec![yuv[0]; 4], vec![yuv[1]], vec![yuv[2]]],
            matrix,
            full_range,
        }
    }

    #[test]
    fn converts_yuv_with_matrix_and_range() {
        // Limited-range BT.709 white, black and pure red.
        let white = to_rgba(
            &picture(DAV1D_MC_BT709, false, [235, 128, 128]),
            None,
            false,
        );
        assert_eq!(white.get_pixel(1, 1).0, [255, 255, 255, 255]);
        let black = to_rgba(&picture(DAV1D_MC_BT709, false, [16, 128, 128]), None, false);
        assert_eq!(black.get_pixel(0, 0).0, [0, 0, 0, 255]);
        let red = to_rgba(&picture(DAV1D_MC_BT709, false, [63, 102, 240]), None, false);
        let [r, g, b, _] = red.get_pixel(0, 0).0;
        assert!(r > 250 && g < 4 && b < 4, "{r} {g} {b}");
        // Full-range BT.601 mid grey.
        let grey = to_rgba(&picture(6, true, [128, 128, 128]), None, false);
        assert_eq!(grey.get_pixel(0, 0).0, [128, 128, 128, 255]);
    }
}
