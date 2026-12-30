//! Declared palette sizes. Only indexed sources report a count; true-colour
//! pixels are never counted.
use crate::{container, Format};

pub(crate) fn color_count(data: &[u8], format: Format) -> Option<u32> {
    match format {
        Format::Png => png(data),
        Format::Bmp => bmp(data),
        Format::Gif => gif(data),
        Format::Tga => tga(data),
        #[cfg(not(target_vendor = "apple"))]
        Format::Tiff => crate::tiff::palette_colors(data),
        _ => None,
    }
}

fn png(data: &[u8]) -> Option<u32> {
    // Colour type 3 (indexed) sits at byte 25 of the IHDR chunk.
    if *data.get(25)? != 3 {
        return None;
    }
    for chunk in container::png_chunks(data) {
        match &chunk.kind {
            b"PLTE" => {
                let len = chunk.data.len() as u32;
                return (len > 0 && len <= 768 && len.is_multiple_of(3)).then_some(len / 3);
            }
            b"IDAT" | b"IEND" => return None,
            _ => {}
        }
    }
    None
}

fn bmp(header: &[u8]) -> Option<u32> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(header.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(header.get(at..at + 4)?.try_into().ok()?));
    let dib = u32_at(14)?;
    let bits = match dib {
        12 => u16_at(24)?,
        40.. => u16_at(28)?,
        _ => return None,
    };
    if !matches!(bits, 1 | 4 | 8) {
        return None;
    }
    let declared = if dib >= 40 {
        u32_at(46).unwrap_or(0)
    } else {
        0
    };
    Some(if declared == 0 {
        1u32 << bits
    } else {
        declared.min(1u32 << bits)
    })
}

fn gif(data: &[u8]) -> Option<u32> {
    let mut count = 0;
    let mut position = 13;
    let flags = *data.get(10)?;
    if flags & 0x80 != 0 {
        count = 1u32 << ((flags & 7) + 1);
        position += count as usize * 3;
    }
    let skip_blocks = |mut position: usize| loop {
        let size = *data.get(position)? as usize;
        position += 1;
        if size == 0 {
            return Some(position);
        }
        position += size;
    };
    loop {
        match *data.get(position)? {
            0x3b => return (count > 0).then_some(count),
            0x21 => position = skip_blocks(position + 2)?,
            0x2c => {
                let flags = *data.get(position + 9)?;
                position += 10;
                if flags & 0x80 != 0 {
                    let local = 1u32 << ((flags & 7) + 1);
                    count = count.max(local);
                    position += local as usize * 3;
                }
                // LZW minimum code size, then the image data blocks.
                position = skip_blocks(position + 1)?;
            }
            _ => return None,
        }
    }
}

fn tga(header: &[u8]) -> Option<u32> {
    if header.len() >= 18 && header[1] == 1 && matches!(header[2], 1 | 9) {
        let count = u16::from_le_bytes([header[5], header[6]]) as u32;
        return (count > 0).then_some(count);
    }
    None
}
