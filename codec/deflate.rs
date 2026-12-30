//! The only DEFLATE entry point in Chromink. PNG text chunks, ZIP members
//! and any future container go through these functions, so every caller gets
//! the same backend, the same output cap and the same error text.
//!
//! Third-party decoders (`png`, `tiff`, the PDF filters) inflate their own
//! streams internally; the workspace pins them to the same `flate2`.
use std::io::Read;

fn inflate(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut output)
        .map_err(|error| format!("解压失败：{error}"))?;
    if output.len() > limit {
        return Err("解压后的数据超过上限".into());
    }
    Ok(output)
}

/// Inflate a zlib stream (RFC 1950), refusing more than `limit` bytes.
pub(crate) fn inflate_zlib(input: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    inflate(flate2::read::ZlibDecoder::new(input), limit)
}

/// Inflate a raw DEFLATE stream (RFC 1951), refusing more than `limit` bytes.
pub(crate) fn inflate_raw(input: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    inflate(flate2::read::DeflateDecoder::new(input), limit)
}

/// Up to the first `limit` bytes of a raw DEFLATE stream, for sniffing.
pub(crate) fn inflate_raw_prefix(input: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    flate2::read::DeflateDecoder::new(input)
        .take(limit as u64)
        .read_to_end(&mut output)
        .map_err(|error| format!("解压失败：{error}"))?;
    Ok(output)
}

/// CRC-32 (ISO-HDLC), as used by PNG chunks and ZIP members.
pub(crate) fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = flate2::Crc::new();
    for part in parts {
        crc.update(part);
    }
    crc.sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn inflates_within_limit_and_rejects_bombs() {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&[7u8; 4096]).unwrap();
        let packed = encoder.finish().unwrap();
        assert_eq!(inflate_zlib(&packed, 4096).unwrap(), vec![7u8; 4096]);
        assert!(inflate_zlib(&packed, 4095).is_err());
    }

    #[test]
    fn crc_matches_png_iend() {
        assert_eq!(crc32(&[b"IEND"]), 0xae42_6082);
    }
}
