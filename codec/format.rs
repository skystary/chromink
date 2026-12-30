//! Content-based format detection. Extensions are only a hint for TGA, the
//! one supported format without a signature.

/// A decodable input format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    Bmp,
    WebP,
    Tiff,
    Tga,
    Jpeg2000,
    Jbig2,
    Pdf,
    Ico,
    /// OpenEXR, tone-mapped to 8 bits.
    Exr,
    /// Radiance RGBE, tone-mapped to 8 bits.
    Hdr,
    JpegXl,
    Avif,
    /// HEIC and other HEIF images (Apple ImageIO).
    Heic,
    /// Photoshop PSD and PSB: the composite stored in the file.
    Psd,
    /// AutoCAD drawing, rendered as a preview.
    Dwg,
    /// Camera RAW, developed by the system (Apple ImageIO).
    Raw,
}

/// Bytes [`sniff`] needs to recognise every format.
pub(crate) const SNIFF_BYTES: usize = 4096;

/// Camera RAW names the system decoder reads on every supported macOS.
const RAW_EXTENSIONS: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "sr2", "srf", "raf", "rw2", "rwl", "orf",
    "pef", "srw", "3fr", "fff", "iiq", "mos", "mrw", "erf",
];

const TGA_FOOTER: &[u8] = b"TRUEVISION-XFILE.\0";

impl Format {
    pub const ALL: [Self; 19] = [
        Self::Png,
        Self::Jpeg,
        Self::Gif,
        Self::Bmp,
        Self::WebP,
        Self::Tiff,
        Self::Tga,
        Self::Jpeg2000,
        Self::Jbig2,
        Self::Pdf,
        Self::Ico,
        Self::Exr,
        Self::Hdr,
        Self::JpegXl,
        Self::Avif,
        Self::Heic,
        Self::Psd,
        Self::Dwg,
        Self::Raw,
    ];

    /// Display name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::Bmp => "BMP",
            Self::WebP => "WebP",
            Self::Tiff => "TIFF",
            Self::Tga => "TGA",
            Self::Jpeg2000 => "JPEG 2000",
            Self::Jbig2 => "JBIG2",
            Self::Pdf => "PDF",
            Self::Ico => "ICO",
            Self::Exr => "OpenEXR",
            Self::Hdr => "Radiance HDR",
            Self::JpegXl => "JPEG XL",
            Self::Avif => "AVIF",
            Self::Heic => "HEIF",
            Self::Psd => "Photoshop",
            Self::Dwg => "DWG",
            Self::Raw => "RAW",
        }
    }

    /// Conventional file extensions, lowercase, preferred first.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
            Self::Gif => &["gif"],
            Self::Bmp => &["bmp"],
            Self::WebP => &["webp"],
            Self::Tiff => &["tif", "tiff"],
            Self::Tga => &["tga"],
            Self::Jpeg2000 => &["jp2", "j2k", "j2c"],
            Self::Jbig2 => &["jb2", "jbig2"],
            Self::Pdf => &["pdf"],
            Self::Ico => &["ico"],
            Self::Exr => &["exr"],
            Self::Hdr => &["hdr"],
            Self::JpegXl => &["jxl"],
            Self::Avif => &["avif"],
            Self::Heic => &["heic", "heif", "hif"],
            Self::Psd => &["psd", "psb"],
            Self::Dwg => &["dwg"],
            Self::Raw => RAW_EXTENSIONS,
        }
    }

    /// Format conventionally named by `extension` (case-insensitive). Used
    /// for file dialogs and associations only; decoding always sniffs.
    pub fn from_extension(extension: &str) -> Option<Self> {
        let extension = extension.to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|format| format.extensions().contains(&extension.as_str()))
    }
}

/// Identify `head` (the first [`SNIFF_BYTES`] or more of a file). `tail` is
/// the last 26 bytes when available, used for the TGA 2.0 footer; `hint` is
/// the file extension, consulted only for signature-less TGA.
pub(crate) fn sniff(head: &[u8], tail: &[u8], hint: Option<&str>) -> Option<Format> {
    let starts = |magic: &[u8]| head.starts_with(magic);
    if starts(b"\x89PNG\r\n\x1a\n") {
        return Some(Format::Png);
    }
    if starts(&[0xff, 0xd8, 0xff]) {
        return Some(Format::Jpeg);
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Some(Format::Gif);
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some(Format::WebP);
    }
    if is_raw(head) {
        return Some(Format::Raw);
    }
    if starts(b"II*\0") || starts(b"MM\0*") || starts(b"II+\0") || starts(b"MM\0+") {
        return Some(Format::Tiff);
    }
    if starts(b"\0\0\0\x0cjP  \r\n\x87\n") || starts(&[0xff, 0x4f, 0xff, 0x51]) {
        return Some(Format::Jpeg2000);
    }
    if starts(b"\x97JB2\r\n\x1a\n") {
        return Some(Format::Jbig2);
    }
    // PDF readers accept the header anywhere in the first kilobyte.
    if head.windows(5).take(1024).any(|window| window == b"%PDF-") {
        return Some(Format::Pdf);
    }
    if starts(&[0xff, 0x0a]) || starts(b"\0\0\0\x0cJXL \r\n\x87\n") {
        return Some(Format::JpegXl);
    }
    if let Some(format) = isobmff(head) {
        return Some(format);
    }
    if head.len() >= 26 && starts(b"8BPS") && matches!(head[4..6], [0, 1] | [0, 2]) {
        return Some(Format::Psd);
    }
    if starts(&[0x76, 0x2f, 0x31, 0x01]) {
        return Some(Format::Exr);
    }
    if starts(b"#?RADIANCE") || starts(b"#?RGBE") {
        return Some(Format::Hdr);
    }
    if head.len() >= 6 && starts(b"AC1") && head[3..6].iter().all(u8::is_ascii_digit) {
        return Some(Format::Dwg);
    }
    if is_ico(head) {
        return Some(Format::Ico);
    }
    if head.len() >= 26 && starts(b"BM") && is_bmp(head) {
        return Some(Format::Bmp);
    }
    let named_tga = hint.is_some_and(|hint| hint.eq_ignore_ascii_case("tga"));
    if is_tga_header(head) && (named_tga || tail.ends_with(TGA_FOOTER)) {
        return Some(Format::Tga);
    }
    None
}

/// AVIF or HEIF by the `ftyp` box brands: the major brand, else the
/// compatible ones (`mif1` files name the codec there).
fn isobmff(head: &[u8]) -> Option<Format> {
    if head.len() < 16 || &head[4..8] != b"ftyp" {
        return None;
    }
    let size = (u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize).min(head.len());
    let brand = |brand: &[u8]| match brand {
        b"avif" | b"avis" => Some(Format::Avif),
        b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" => Some(Format::Heic),
        _ => None,
    };
    brand(&head[8..12]).or_else(|| {
        let compatible = head.get(16..size.max(16))?;
        let brands = compatible.as_chunks::<4>().0;
        brands
            .iter()
            .find_map(|candidate| brand(candidate))
            .or_else(|| {
                brands
                    .iter()
                    .any(|candidate| matches!(candidate, b"mif1" | b"msf1"))
                    .then_some(Format::Heic)
            })
    })
}

/// ICO directory: reserved 0, type 1, at least one entry whose reserved
/// byte is 0.
fn is_ico(head: &[u8]) -> bool {
    head.len() >= 22
        && head.starts_with(&[0, 0, 1, 0])
        && u16::from_le_bytes([head[4], head[5]]) > 0
        && head[9] == 0
}

/// RAW containers with their own signature. TIFF-based RAW (DNG, NEF,
/// ARW, …) sniffs as TIFF and is told apart by the system decoder; CR2 is
/// TIFF with a `CR` marker.
fn is_raw(head: &[u8]) -> bool {
    let starts = |magic: &[u8]| head.starts_with(magic);
    (head.len() >= 12 && &head[4..12] == b"ftypcrx ")
        || starts(b"FUJIFILMCCD-RAW")
        || (head.len() >= 14 && starts(b"II") && &head[6..14] == b"HEAPCCDR")
        || starts(b"\0MRM")
        || starts(b"IIRO")
        || starts(b"IIRS")
        || starts(b"MMOR")
        || starts(b"IIU\0")
        || (head.len() >= 10 && starts(b"II*\0") && &head[8..10] == b"CR")
}

fn is_bmp(head: &[u8]) -> bool {
    let dib = u32::from_le_bytes([head[14], head[15], head[16], head[17]]);
    matches!(dib, 12 | 40 | 52 | 56 | 64 | 108 | 124)
}

fn is_tga_header(head: &[u8]) -> bool {
    if head.len() < 18 {
        return false;
    }
    let (map, kind, depth) = (head[1], head[2], head[16]);
    let width = u16::from_le_bytes([head[12], head[13]]);
    let height = u16::from_le_bytes([head[14], head[15]]);
    let mapped = matches!(kind, 1 | 9);
    map <= 1
        && matches!(kind, 1 | 2 | 3 | 9 | 10 | 11)
        && (map == 1) == mapped
        && matches!(depth, 8 | 15 | 16 | 24 | 32)
        && width > 0
        && height > 0
        && head[17] & 0xc0 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_signatures_regardless_of_name() {
        assert_eq!(
            sniff(b"\x89PNG\r\n\x1a\n....", b"", Some("jpg")),
            Some(Format::Png)
        );
        assert_eq!(
            sniff(&[0xff, 0xd8, 0xff, 0xe0], b"", Some("png")),
            Some(Format::Jpeg)
        );
        assert_eq!(
            sniff(b"RIFF\0\0\0\0WEBPVP8 ", b"", None),
            Some(Format::WebP)
        );
        assert_eq!(sniff(b"junk\n%PDF-1.7", b"", None), Some(Format::Pdf));
        assert_eq!(sniff(b"P6\n2 2\n255\n", b"", Some("ppm")), None);
        assert_eq!(sniff(b"<svg xmlns=\"\">", b"", Some("svg")), None);
        let ftyp = |major: &[u8], compatible: &[u8]| {
            let mut head = ((16 + compatible.len()) as u32).to_be_bytes().to_vec();
            head.extend_from_slice(b"ftyp");
            head.extend_from_slice(major);
            head.extend_from_slice(&[0; 4]);
            head.extend_from_slice(compatible);
            head
        };
        assert_eq!(
            sniff(&ftyp(b"avif", b"mif1"), b"", None),
            Some(Format::Avif)
        );
        assert_eq!(
            sniff(&ftyp(b"mif1", b"miafavif"), b"", None),
            Some(Format::Avif)
        );
        assert_eq!(
            sniff(&ftyp(b"heic", b"mif1"), b"", None),
            Some(Format::Heic)
        );
        assert_eq!(
            sniff(&ftyp(b"mif1", b"heic"), b"", None),
            Some(Format::Heic)
        );
        assert_eq!(sniff(&ftyp(b"qt  ", b"qt  "), b"", None), None);
        assert_eq!(sniff(&[0xff, 0x0a, 0xfa], b"", None), Some(Format::JpegXl));
        assert_eq!(sniff(b"AC1032\0\0", b"", None), Some(Format::Dwg));
        assert_eq!(sniff(b"FUJIFILMCCD-RAW 0201", b"", None), Some(Format::Raw));
        assert_eq!(
            sniff(b"\0\0\0\x18ftypcrx \0\0\0\x01", b"", None),
            Some(Format::Raw)
        );
        assert_eq!(
            sniff(b"II*\0\x10\0\0\0CR\x02\0", b"", None),
            Some(Format::Raw)
        );
        assert_eq!(sniff(b"#?RADIANCE\n", b"", None), Some(Format::Hdr));
        assert_eq!(
            sniff(&[0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0], b"", None),
            Some(Format::Exr)
        );
        let mut psd = b"8BPS\0\x01".to_vec();
        psd.resize(26, 0);
        assert_eq!(sniff(&psd, b"", None), Some(Format::Psd));
        let mut ico = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0];
        ico.resize(22, 0);
        assert_eq!(sniff(&ico, b"", None), Some(Format::Ico));
        assert_eq!(sniff(b"not an image", b"", Some("png")), None);
    }

    #[test]
    fn tga_needs_a_name_or_footer() {
        let mut header = [0u8; 18];
        header[2] = 2;
        header[12] = 4;
        header[14] = 4;
        header[16] = 32;
        assert_eq!(sniff(&header, b"", None), None);
        assert_eq!(sniff(&header, b"", Some("TGA")), Some(Format::Tga));
        let mut tail = vec![0u8; 8];
        tail.extend_from_slice(TGA_FOOTER);
        assert_eq!(sniff(&header, &tail, None), Some(Format::Tga));
    }

    #[test]
    fn extensions_round_trip() {
        for format in Format::ALL {
            for extension in format.extensions() {
                assert_eq!(Format::from_extension(extension), Some(format));
            }
        }
    }
}
