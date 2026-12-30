//! Container framing shared by metadata extraction, export and palette counting.
use std::io::{self, Read};

pub(crate) const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// One PNG chunk. `range` covers length, type, data and CRC.
pub(crate) struct PngChunk<'a> {
    pub kind: [u8; 4],
    pub data: &'a [u8],
    pub range: std::ops::Range<usize>,
}

/// Chunks of a PNG file, stopping after `IEND` or at the first truncation.
pub(crate) fn png_chunks(data: &[u8]) -> impl Iterator<Item = PngChunk<'_>> {
    png_from(
        data,
        if data.starts_with(PNG_SIGNATURE) {
            PNG_SIGNATURE.len()
        } else {
            data.len()
        },
    )
}

pub(crate) fn png_body(data: &[u8]) -> impl Iterator<Item = PngChunk<'_>> {
    png_from(data, 0)
}

fn png_from(data: &[u8], mut position: usize) -> impl Iterator<Item = PngChunk<'_>> {
    std::iter::from_fn(move || {
        let header = data.get(position..position + 8)?;
        let length = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        let end = position.checked_add(12)?.checked_add(length)?;
        if end > data.len() {
            position = data.len();
            return None;
        }
        let chunk = PngChunk {
            kind: header[4..8].try_into().ok()?,
            data: &data[position + 8..position + 8 + length],
            range: position..end,
        };
        position = if &chunk.kind == b"IEND" {
            data.len()
        } else {
            end
        };
        Some(chunk)
    })
}

/// Serialise one PNG chunk with its CRC.
#[cfg(any(test, target_vendor = "apple"))]
pub(crate) fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(data.len() + 12);
    chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
    chunk.extend_from_slice(kind);
    chunk.extend_from_slice(data);
    chunk.extend_from_slice(&crate::deflate::crc32(&[kind, data]).to_be_bytes());
    chunk
}

/// Next JPEG segment before the scan data. The length excludes the header.
pub(crate) fn jpeg_header(reader: &mut impl Read) -> io::Result<Option<(u8, usize)>> {
    // Also bound the work spent on malformed runs of fill or restart markers.
    let mut byte = [0];
    let mut marker = false;
    for _ in 0..65536 {
        reader.read_exact(&mut byte)?;
        match (marker, byte[0]) {
            (_, 0xff) => marker = true,
            (false, _) | (_, 0 | 0xd9 | 0xda) => return Ok(None),
            (_, 0x01 | 0xd0..=0xd8) => marker = false,
            (_, id) => {
                let mut len = [0; 2];
                reader.read_exact(&mut len)?;
                return Ok(usize::from(u16::from_be_bytes(len))
                    .checked_sub(2)
                    .map(|len| (id, len)));
            }
        }
    }
    Ok(None)
}

/// Initial JPEG application segments, including their marker and length.
pub(crate) fn jpeg_apps(data: &[u8]) -> impl Iterator<Item = (u8, std::ops::Range<usize>)> + '_ {
    let mut rest = data.get(2..).unwrap_or_default();
    std::iter::from_fn(move || {
        let (marker, len) = jpeg_header(&mut rest).ok()??;
        if !(0xe0..=0xef).contains(&marker) || len > rest.len() {
            return None;
        }
        let start = data.len() - rest.len() - 4;
        rest = &rest[len..];
        Some((marker, start..data.len() - rest.len()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_walk_stops_at_iend_and_truncation() {
        let mut file = PNG_SIGNATURE.to_vec();
        file.extend(png_chunk(b"tEXt", b"a\0b"));
        file.extend(png_chunk(b"IEND", b""));
        file.extend(png_chunk(b"tEXt", b"after"));
        let kinds: Vec<_> = png_chunks(&file).map(|chunk| chunk.kind).collect();
        assert_eq!(kinds, [*b"tEXt", *b"IEND"]);
        let truncated = &file[..file.len() - 20];
        assert_eq!(png_chunks(truncated).count(), 1);
    }

    #[test]
    fn jpeg_walk_skips_fill_bytes() {
        let data = [0xff, 0xd8, 0xff, 0xff, 0xe1, 0, 4, 1, 2, 0xff, 0xda, 0, 2];
        assert_eq!(jpeg_header(&mut &data[2..]).unwrap(), Some((0xe1, 2)));
        assert_eq!(jpeg_apps(&data).next(), Some((0xe1, 3..9)));
        assert!(jpeg_apps(&data[..8]).next().is_none());
    }
}
