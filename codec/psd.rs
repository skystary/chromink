//! Photoshop PSD and PSB (large document): only the composite image the
//! file stores ("maximise compatibility"); layers are never composited here.
//! PSB differs in wider section lengths and RLE row counts.
//!
//! Modes: bitmap, greyscale, duotone (as greyscale), indexed, RGB, CMYK,
//! multichannel (first channel) and Lab; 1, 8, 16 and 32 bits; raw, RLE and
//! ZIP compression. The first extra channel is transparency only when the
//! layer section says so (negative layer count), as Photoshop writes it.
use crate::limits::{validate_decode, Cancel};
use image::RgbaImage;

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.data.len());
        let end = end.ok_or("Photoshop 文件不完整")?;
        let bytes = &self.data[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }

    /// A section length: 4 bytes, or 8 in PSB where `wide`.
    fn length(&mut self, wide: bool) -> Result<usize, String> {
        let length = if wide {
            self.u64()?
        } else {
            u64::from(self.u32()?)
        };
        usize::try_from(length).map_err(|_| "Photoshop 段长度无效".into())
    }

    fn section(&mut self, wide: bool) -> Result<&'a [u8], String> {
        let length = self.length(wide)?;
        self.take(length)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    large: bool,
    channels: usize,
    width: u32,
    height: u32,
    depth: u16,
    mode: u16,
}

fn header(reader: &mut Reader) -> Result<Header, String> {
    if reader.take(4)? != b"8BPS" {
        return Err("不是 Photoshop 文件".into());
    }
    let version = reader.u16()?;
    reader.take(6)?;
    let channels = usize::from(reader.u16()?);
    let height = reader.u32()?;
    let width = reader.u32()?;
    let depth = reader.u16()?;
    let mode = reader.u16()?;
    if !matches!(version, 1 | 2) || channels == 0 || !matches!(depth, 1 | 8 | 16 | 32) {
        return Err("Photoshop 文件头无效".into());
    }
    validate_decode(width, height)?;
    Ok(Header {
        large: version == 2,
        channels,
        width,
        height,
        depth,
        mode,
    })
}

pub(crate) fn dimensions(head: &[u8]) -> Result<(u32, u32), String> {
    let header = header(&mut Reader { data: head, at: 0 })?;
    Ok((header.width, header.height))
}

/// PackBits rows into `output`, each `row` bytes long.
fn unpack_bits(input: &[u8], row: usize, output: &mut Vec<u8>) -> Result<(), String> {
    let start = output.len();
    let mut at = 0;
    while output.len() - start < row {
        let &control = input.get(at).ok_or("Photoshop RLE 数据不完整")?;
        at += 1;
        match control as i8 {
            -128 => {}
            n if n < 0 => {
                let &value = input.get(at).ok_or("Photoshop RLE 数据不完整")?;
                at += 1;
                output.extend(std::iter::repeat_n(value, (1 - n as isize) as usize));
            }
            n => {
                let count = n as usize + 1;
                let literal = input
                    .get(at..at + count)
                    .ok_or("Photoshop RLE 数据不完整")?;
                at += count;
                output.extend_from_slice(literal);
            }
        }
    }
    output.truncate(start + row);
    Ok(())
}

/// Undo ZIP-with-prediction: per-row horizontal deltas at the sample size.
fn unpredict(plane: &mut [u8], row: usize, depth: u16) {
    for line in plane.chunks_exact_mut(row) {
        match depth {
            16 => {
                for i in (2..line.len() - line.len() % 2).step_by(2) {
                    let previous = u16::from_be_bytes([line[i - 2], line[i - 1]]);
                    let value = u16::from_be_bytes([line[i], line[i + 1]]).wrapping_add(previous);
                    line[i..i + 2].copy_from_slice(&value.to_be_bytes());
                }
            }
            32 => {
                // Bytes are deltas, then each row is split into byte planes.
                for i in 1..line.len() {
                    line[i] = line[i].wrapping_add(line[i - 1]);
                }
                let width = line.len() / 4;
                let planes = line.to_vec();
                for x in 0..width {
                    for byte in 0..4 {
                        line[x * 4 + byte] = planes[byte * width + x];
                    }
                }
            }
            _ => {
                for i in 1..line.len() {
                    line[i] = line[i].wrapping_add(line[i - 1]);
                }
            }
        }
    }
}

/// One stored channel converted to 8 bits per sample.
fn to_8bit(plane: &[u8], header: &Header) -> Vec<u8> {
    let (width, height) = (header.width as usize, header.height as usize);
    match header.depth {
        1 => {
            let row = width.div_ceil(8);
            let mut output = Vec::with_capacity(width * height);
            for line in plane.chunks_exact(row).take(height) {
                // Bitmap mode: a set bit is black.
                output.extend((0..width).map(|x| {
                    if line[x / 8] & (0x80 >> (x % 8)) != 0 {
                        0
                    } else {
                        255
                    }
                }));
            }
            output
        }
        16 => plane
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| ((u32::from(u16::from_be_bytes(pair)) * 255 + 32_767) / 65_535) as u8)
            .collect(),
        32 => plane
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&bytes| {
                // 32-bit documents are linear light.
                let value = f32::from_be_bytes(bytes);
                let value = if value.is_finite() {
                    value.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let encoded = if value <= 0.003_130_8 {
                    12.92 * value
                } else {
                    1.055 * value.powf(1.0 / 2.4) - 0.055
                };
                (encoded * 255.0 + 0.5) as u8
            })
            .collect(),
        _ => plane.to_vec(),
    }
}

/// CIE Lab (D50, 8-bit Photoshop encoding) to sRGB.
fn lab_to_rgb(l: u8, a: u8, b: u8) -> [u8; 3] {
    let l = f32::from(l) * 100.0 / 255.0;
    let (a, b) = (f32::from(a) - 128.0, f32::from(b) - 128.0);
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let inverse = |t: f32| {
        if t > 6.0 / 29.0 {
            t * t * t
        } else {
            3.0 * (6.0f32 / 29.0).powi(2) * (t - 4.0 / 29.0)
        }
    };
    let (x, y, z) = (0.9642 * inverse(fx), inverse(fy), 0.8249 * inverse(fz));
    // XYZ (D50) to linear sRGB, Bradford-adapted to D65.
    let linear = [
        3.134_14 * x - 1.617_39 * y - 0.490_62 * z,
        -0.978_77 * x + 1.916_14 * y + 0.033_45 * z,
        0.071_95 * x - 0.228_99 * y + 1.405_24 * z,
    ];
    linear.map(|value| {
        let value = value.clamp(0.0, 1.0);
        let encoded = if value <= 0.003_130_8 {
            12.92 * value
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0 + 0.5) as u8
    })
}

pub(crate) fn decode(data: &[u8], control: &dyn Cancel) -> Result<RgbaImage, String> {
    let mut reader = Reader { data, at: 0 };
    let header = header(&mut reader)?;
    let palette = reader.section(false)?;
    reader.section(false)?; // image resources
    let layers = reader.section(header.large)?;
    // Layer info: its length, then a signed layer count; negative means the
    // first extra channel of the composite is its transparency.
    let transparent = {
        let mut info = Reader {
            data: layers,
            at: 0,
        };
        info.length(header.large)
            .and_then(|length| if length >= 2 { info.u16() } else { Ok(0) })
            .is_ok_and(|count| (count as i16) < 0)
    };
    let compression = reader.u16()?;
    let (width, height) = (header.width as usize, header.height as usize);
    let row = match header.depth {
        1 => width.div_ceil(8),
        depth => width * usize::from(depth / 8),
    };
    let color_channels = match header.mode {
        3 | 9 => 3,
        4 => 4,
        _ => 1,
    };
    // Only the channels needed: colour, plus transparency when present.
    let wanted = (color_channels + usize::from(transparent)).min(header.channels);
    if wanted < color_channels {
        return Err("Photoshop 合成图通道不足".into());
    }
    let plane_bytes = row.checked_mul(height).ok_or("Photoshop 尺寸无效")?;
    let mut planes: Vec<Vec<u8>> = Vec::with_capacity(wanted);
    match compression {
        0 => {
            for _ in 0..wanted {
                planes.push(reader.take(plane_bytes)?.to_vec());
            }
        }
        1 => {
            let rows = header.channels * height;
            let mut counts = Vec::with_capacity(rows);
            for _ in 0..rows {
                counts.push(if header.large {
                    reader.u32()? as usize
                } else {
                    usize::from(reader.u16()?)
                });
            }
            for channel in 0..wanted {
                control.check()?;
                let mut plane = Vec::with_capacity(plane_bytes);
                for &count in &counts[channel * height..(channel + 1) * height] {
                    unpack_bits(reader.take(count)?, row, &mut plane)?;
                }
                planes.push(plane);
            }
        }
        2 | 3 => {
            let all = plane_bytes * header.channels;
            let rest = &data[reader.at..];
            let mut inflated = crate::deflate::inflate_zlib(rest, all)?;
            if inflated.len() < plane_bytes * wanted {
                return Err("Photoshop ZIP 数据不完整".into());
            }
            for channel in 0..wanted {
                let mut plane =
                    inflated[channel * plane_bytes..(channel + 1) * plane_bytes].to_vec();
                if compression == 3 {
                    unpredict(&mut plane, row, header.depth);
                }
                planes.push(plane);
            }
            inflated.clear();
        }
        _ => return Err("不支持的 Photoshop 压缩方式".into()),
    }
    control.check()?;
    let planes: Vec<Vec<u8>> = planes.iter().map(|plane| to_8bit(plane, &header)).collect();
    let count = width * height;
    if planes.iter().any(|plane| plane.len() < count) {
        return Err("Photoshop 合成图数据不完整".into());
    }
    let alpha = transparent.then(|| planes.get(color_channels)).flatten();
    let mut rgba = Vec::with_capacity(count * 4);
    match header.mode {
        3 | 9 => {
            for ((&a, &b), &c) in planes[0][..count].iter().zip(&planes[1]).zip(&planes[2]) {
                let [r, g, b] = if header.mode == 9 {
                    lab_to_rgb(a, b, c)
                } else {
                    [a, b, c]
                };
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        4 => {
            // Photoshop stores CMYK inverted: 255 is no ink.
            let mut ink = Vec::with_capacity(count * 4);
            for (i, &cyan) in planes[0][..count].iter().enumerate() {
                let pixel = [cyan, planes[1][i], planes[2][i], planes[3][i]];
                ink.extend_from_slice(&pixel.map(|value| 255 - value));
            }
            let rgb = chromink_color::pixel::cmyk_to_rgb(&ink, count)?;
            for &[r, g, b] in rgb.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        2 => {
            if palette.len() < 768 {
                return Err("Photoshop 索引色缺少调色板".into());
            }
            for &index in &planes[0][..count] {
                let index = usize::from(index);
                rgba.extend_from_slice(&[
                    palette[index],
                    palette[256 + index],
                    palette[512 + index],
                    255,
                ]);
            }
        }
        _ => {
            for &gray in &planes[0][..count] {
                rgba.extend_from_slice(&[gray, gray, gray, 255]);
            }
        }
    }
    if let Some(alpha) = alpha {
        for (pixel, &value) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(alpha) {
            pixel[3] = value;
        }
    }
    RgbaImage::from_raw(header.width, header.height, rgba)
        .ok_or_else(|| "Photoshop 尺寸无效".into())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal PSD/PSB: RGB(A) 8-bit, RLE when `rle`.
    pub(crate) fn sample(large: bool, rle: bool, transparent: bool) -> Vec<u8> {
        let (width, height) = (3u32, 2u32);
        let channels: u16 = if transparent { 4 } else { 3 };
        let mut file = b"8BPS".to_vec();
        file.extend_from_slice(&(if large { 2u16 } else { 1 }).to_be_bytes());
        file.extend_from_slice(&[0; 6]);
        file.extend_from_slice(&channels.to_be_bytes());
        file.extend_from_slice(&height.to_be_bytes());
        file.extend_from_slice(&width.to_be_bytes());
        file.extend_from_slice(&8u16.to_be_bytes());
        file.extend_from_slice(&3u16.to_be_bytes());
        file.extend_from_slice(&0u32.to_be_bytes()); // colour mode data
        file.extend_from_slice(&0u32.to_be_bytes()); // resources
        let mut layer_info = Vec::new();
        if transparent {
            let info = (-1i16).to_be_bytes();
            if large {
                layer_info.extend_from_slice(&(info.len() as u64).to_be_bytes());
            } else {
                layer_info.extend_from_slice(&(info.len() as u32).to_be_bytes());
            }
            layer_info.extend_from_slice(&info);
        }
        if large {
            file.extend_from_slice(&(layer_info.len() as u64).to_be_bytes());
        } else {
            file.extend_from_slice(&(layer_info.len() as u32).to_be_bytes());
        }
        file.extend_from_slice(&layer_info);
        let values = [10u8, 20, 30, 40];
        let values = &values[..usize::from(channels)];
        file.extend_from_slice(&u16::from(rle).to_be_bytes());
        if rle {
            // Each row: one run of `width` copies.
            let run = [(1 - width as i32) as i8 as u8];
            for _ in 0..usize::from(channels) * height as usize {
                if large {
                    file.extend_from_slice(&2u32.to_be_bytes());
                } else {
                    file.extend_from_slice(&2u16.to_be_bytes());
                }
            }
            for &value in values {
                for _ in 0..height {
                    file.extend_from_slice(&[run[0], value]);
                }
            }
        } else {
            for &value in values {
                file.extend(std::iter::repeat_n(value, (width * height) as usize));
            }
        }
        file
    }

    #[test]
    fn reads_the_stored_composite_of_psd_and_psb() {
        for large in [false, true] {
            for rle in [false, true] {
                let file = sample(large, rle, false);
                assert_eq!(dimensions(&file).unwrap(), (3, 2));
                let image = decode(&file, &()).unwrap();
                assert!(image.pixels().all(|pixel| pixel.0 == [10, 20, 30, 255]));
                let image = decode(&sample(large, rle, true), &()).unwrap();
                assert!(image.pixels().all(|pixel| pixel.0 == [10, 20, 30, 40]));
            }
        }
    }

    #[test]
    fn unpacks_packbits_and_bitmaps() {
        let mut output = Vec::new();
        unpack_bits(&[2, 1, 2, 3, 0xfe, 9], 6, &mut output).unwrap();
        assert_eq!(output, [1, 2, 3, 9, 9, 9]);
        let header = Header {
            large: false,
            channels: 1,
            width: 3,
            height: 1,
            depth: 1,
            mode: 0,
        };
        assert_eq!(to_8bit(&[0b1010_0000], &header), [0, 255, 0]);
        assert_eq!(lab_to_rgb(255, 128, 128), [255, 255, 255]);
    }
}
