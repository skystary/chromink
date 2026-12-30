//! Image and PDF decoding with one standard entry point per operation:
//! `detect`, `items`, `decode`, `encode` and `info`. Formats are recognised
//! by content, never by extension; ZIP members are addressed by virtual
//! paths and read in place. Format-specific modules stay private so callers
//! never branch on PNG, GIF, TIFF, PDF or archive details.
//!
//! ```no_run
//! use chromink_codec::{decode, items, supports};
//!
//! # fn main() -> Result<(), String> {
//! let path = std::path::Path::new("scan.pdf");
//! if supports(path) {
//!     for item in items(path)? {
//!         let rgba = decode(path, &item, &())?;
//!         println!("{}×{}", rgba.width(), rgba.height());
//!     }
//! }
//! # Ok(())
//! # }
//! ```
use image::RgbaImage;
use limits::Cancel;
use std::path::{Path, PathBuf};

mod archive;
mod avif;
mod container;
mod deflate;
mod dwg;
mod encode;
mod format;
mod jbig2;
#[cfg(not(target_vendor = "apple"))]
mod jpeg2000;
mod jxl;
pub use chromink_platform::limits;
mod metadata;
mod palette;
mod pdf;
#[cfg(not(target_vendor = "apple"))]
mod psd;
mod raster;
mod source;
mod system;
#[cfg(not(target_vendor = "apple"))]
mod tiff;

pub use format::Format;
/// EXIF/TIFF orientation of a source; see [`Item::orientation`] and [`orient`].
pub use image::metadata::Orientation;
pub use metadata::{Field, Info, Section, SectionKind};

/// Every conventional input extension, for file dialogs and associations.
/// Decoding never trusts extensions; see [`detect`].
pub const FORMATS: &[&str] = &[
    "png", "jpg", "jpeg", "bmp", "webp", "gif", "tif", "tiff", "tga", "jp2", "j2k", "j2c", "jb2",
    "jbig2", "pdf", "ico", "exr", "hdr", "jxl", "avif", "heic", "heif", "hif", "psd", "psb", "dwg",
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "sr2", "srf", "raf", "rw2", "rwl", "orf",
    "pef", "srw", "3fr", "fff", "iiq", "mos", "mrw", "erf",
];

/// Whether this build carries its own decoder for `format`. On Apple
/// platforms the system decodes everything it can read on every supported
/// macOS, so only what it lacks is built in: JBIG2, PDF, DWG, and AVIF /
/// JPEG XL (system support starts at macOS 13 / 14).
fn own_decoder(format: Format) -> bool {
    match format {
        Format::Heic | Format::Raw => false,
        Format::Png
        | Format::Jpeg
        | Format::WebP
        | Format::Gif
        | Format::Bmp
        | Format::Tiff
        | Format::Tga
        | Format::Jpeg2000
        | Format::Ico
        | Format::Exr
        | Format::Hdr
        | Format::Psd => !cfg!(target_vendor = "apple"),
        _ => true,
    }
}

/// Conventional extensions of the archives [`archive_members`] opens in
/// place (ZIP, RAR, 7z and their comic-book names). Detection uses content.
pub const ARCHIVE_EXTENSIONS: &[&str] = &["zip", "cbz", "rar", "cbr", "7z", "cb7"];

/// Where one decodable image sits inside a source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Position {
    /// The whole file is one image.
    Single,
    /// One frame or page of a multi-image GIF, TIFF or JBIG2, zero-based.
    Frame(u32),
    /// One painted image object inside a PDF, zero-based page and image index.
    Page { page: u32, image: u32 },
}

/// One decodable image reported by [`items`].
#[derive(Clone, Debug)]
pub struct Item {
    format: Format,
    width: u32,
    height: u32,
    palette_colors: Option<u32>,
    position: Position,
    orientation: Orientation,
    preview_only: bool,
}

impl Item {
    fn new(
        format: Format,
        (width, height): (u32, u32),
        palette_colors: Option<u32>,
        position: Position,
    ) -> Self {
        Self {
            format,
            width,
            height,
            palette_colors,
            position,
            orientation: Orientation::NoTransforms,
            preview_only: false,
        }
    }

    fn oriented(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Whether [`decode`] gives only a preview stored in the file (a DWG's
    /// thumbnail) and [`decode_detail`] renders the full content.
    pub fn preview_only(&self) -> bool {
        self.preview_only
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// Stored pixel width, before [`Item::orientation`] is applied.
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// How the stored pixels must be turned to display upright (EXIF or
    /// TIFF `Orientation`). [`decode`] never applies it; viewers do, editors
    /// do not.
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Size after [`Item::orientation`] is applied.
    pub fn upright_size(&self) -> (u32, u32) {
        use Orientation::*;
        match self.orientation {
            Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH => (self.height, self.width),
            _ => (self.width, self.height),
        }
    }

    /// Declared palette size of the source, when it is an indexed image.
    pub fn palette_colors(&self) -> Option<u32> {
        self.palette_colors
    }

    pub fn position(&self) -> Position {
        self.position
    }

    /// Zero-based PDF page, when the item comes from a PDF.
    pub fn page(&self) -> Option<u32> {
        match self.position {
            Position::Page { page, .. } => Some(page),
            _ => None,
        }
    }

    /// Zero-based image index on a PDF page.
    pub fn image(&self) -> Option<u32> {
        match self.position {
            Position::Page { image, .. } => Some(image),
            _ => None,
        }
    }

    /// Zero-based frame or page index for GIF/TIFF/JBIG2 sources.
    pub fn frame(&self) -> Option<u32> {
        match self.position {
            Position::Frame(index) => Some(index),
            _ => None,
        }
    }
}

/// One encoded export: the canonical file extension and its bytes.
pub struct Encoded {
    pub(crate) extension: &'static str,
    pub(crate) bytes: Vec<u8>,
}

impl Encoded {
    /// Canonical extension for the chosen format, without a leading dot.
    pub fn extension(&self) -> &'static str {
        self.extension
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Encode RGBA pixels for export. `format` accepts `jpg`/`jpeg`, `png` or
/// `webp`; JPEG alpha is flattened over white.
///
/// With `source`, its ICC profile, EXIF and same-container text metadata are
/// carried over, and the orientation says how `image` must be turned to
/// display upright: pass [`Item::orientation`] when exporting stored pixels
/// (viewer), [`Orientation::NoTransforms`] when the pixels are already what
/// the user saw (editor).
pub fn encode(
    image: &RgbaImage,
    format: &str,
    quality: u8,
    source: Option<(&Path, Orientation)>,
) -> Result<Encoded, String> {
    encode::encode(image, format, quality, source)
}

/// Pixels of an HDR image as half floats.
pub use chromink_platform::HdrPixels;

/// An HDR rendition for display only: linear extended-range sRGB, alpha
/// premultiplied, each sample an IEEE half float stored as its bits. 1.0 is
/// SDR white; brighter highlights go above it. Export and print never use
/// it.
#[derive(Clone)]
pub struct HdrImage {
    pixels: HdrPixels,
    headroom: f32,
}

impl HdrImage {
    /// Wrap decoded half floats; `None` when nothing exceeds SDR white.
    fn from_pixels(pixels: HdrPixels) -> Option<Self> {
        let headroom = pixels
            .as_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| &pixel[..3])
            .map(|&bits| half::f16::from_bits(bits).to_f32())
            .filter(|value| value.is_finite())
            .fold(0.0f32, f32::max);
        (headroom > 1.0 + 1.0 / 256.0).then_some(Self { pixels, headroom })
    }

    pub fn width(&self) -> u32 {
        self.pixels.width()
    }

    pub fn height(&self) -> u32 {
        self.pixels.height()
    }

    /// Half-float bits, RGBA, row-major.
    pub fn samples(&self) -> &[u16] {
        self.pixels.as_raw()
    }

    /// Brightest sample relative to SDR white.
    pub fn headroom(&self) -> f32 {
        self.headroom
    }

    /// The part at `x, y, width, height`, rounded and clamped like an SDR
    /// crop; `None` when empty.
    pub fn cropped(&self, x: f64, y: f64, width: f64, height: f64) -> Option<Self> {
        let x = x.round().clamp(0.0, f64::from(self.width())) as u32;
        let y = y.round().clamp(0.0, f64::from(self.height())) as u32;
        let width = (width.round().max(1.0) as u32).min(self.width().saturating_sub(x));
        let height = (height.round().max(1.0) as u32).min(self.height().saturating_sub(y));
        (width > 0 && height > 0).then(|| Self {
            pixels: image::imageops::crop_imm(&self.pixels, x, y, width, height).to_image(),
            headroom: self.headroom,
        })
    }

    /// Turn like [`orient`] (pixels are only moved, never blended).
    pub fn oriented(self, orientation: Orientation) -> Self {
        let mut image = image::DynamicImage::ImageRgba16(self.pixels);
        image.apply_orientation(orientation);
        Self {
            pixels: image.into_rgba16(),
            headroom: self.headroom,
        }
    }
}

/// Longest side of an [`HdrImage`].
pub const HDR_SIDE: u32 = 4096;

/// The HDR rendition of `item` when the source has content above SDR
/// white (OpenEXR, Radiance, PQ/HLG images, gain-map photos), decoded by
/// the system; `None` otherwise or where the system cannot (gain maps need
/// macOS 14). Stored orientation, at most [`HDR_SIDE`] pixels long.
pub fn hdr(path: &Path, item: &Item) -> Option<HdrImage> {
    if !system::handles(item.format) {
        return None;
    }
    system::hdr(path, item.frame(), HDR_SIDE).and_then(HdrImage::from_pixels)
}

/// Turn stored pixels upright for display.
pub fn orient(image: RgbaImage, orientation: Orientation) -> RgbaImage {
    if orientation == Orientation::NoTransforms {
        return image;
    }
    let mut image = image::DynamicImage::ImageRgba8(image);
    image.apply_orientation(orientation);
    image.into_rgba8()
}

/// Format of `path` (a file or an archive member), detected from content.
pub fn detect(path: &Path) -> Option<Format> {
    // Only opening an image needs the system's TIFF/RAW distinction.
    // Reading stored metadata must never instantiate an image decoder.
    match source::sniff(path) {
        Some(Format::Raw | Format::Tiff) if system::is_raw(path) => Some(Format::Raw),
        Some(Format::Raw) => None,
        format => format,
    }
}

/// Whether `path` holds a decodable image, judged by content.
pub fn supports(path: &Path) -> bool {
    detect(path).is_some()
}

/// Information panel data for `path`; see [`Info`].
pub fn info(path: &Path) -> Info {
    metadata::read(path)
}

/// Whether `path` is a ZIP, RAR or 7z archive on disk, judged by content.
pub fn is_archive(path: &Path) -> bool {
    path.is_file() && archive::is_archive(path)
}

/// Virtual paths (`<archive>/<member>`) of every image in an archive, in
/// entry order. Members are read in place, never extracted to disk.
pub fn archive_members(path: &Path) -> Result<Vec<PathBuf>, String> {
    archive::members(path)
}

/// Whether `path` addresses a member inside an archive rather than a file.
pub fn is_archive_member(path: &Path) -> bool {
    archive::split(path).is_some()
}

/// The file on disk that holds `path`: itself, or the archive around it.
pub fn host_file(path: &Path) -> PathBuf {
    source::host(path)
}

/// Size in bytes of `path`, or the uncompressed size of an archive member.
pub fn file_size(path: &Path) -> u64 {
    source::stamp(path).map(|stamp| stamp.bytes).unwrap_or(0)
}

/// The motion half of a Live Photo: a QuickTime movie beside `path` with
/// the same name (`IMG_0001.HEIC` + `IMG_0001.MOV`, as Photos exports
/// them), when `path` is a HEIF or JPEG file on disk. Playing it is the
/// platform's job; nothing here decodes video.
pub fn live_photo_video(path: &Path) -> Option<PathBuf> {
    if is_archive_member(path) || !matches!(detect(path)?, Format::Heic | Format::Jpeg) {
        return None;
    }
    ["mov", "MOV", "Mov"]
        .into_iter()
        .map(|extension| path.with_extension(extension))
        .find(|candidate| source::is_quicktime(candidate))
}

/// List every decodable image in `path`, in presentation order.
pub fn items(path: &Path) -> Result<Vec<Item>, String> {
    let format = detect(path).ok_or("不支持的格式")?;
    let frames = |sizes: Vec<chromink_platform::Frame>, palette: Option<u32>| {
        sizes
            .into_iter()
            .enumerate()
            .map(|(index, (size, orientation))| {
                Item::new(format, size, palette, Position::Frame(index as u32))
                    .oriented(orientation)
            })
            .collect()
    };
    let upright = |sizes: Vec<(u32, u32)>| {
        sizes
            .into_iter()
            .map(|size| (size, Orientation::NoTransforms))
            .collect()
    };
    // The system decoder first; the crate's own when it cannot read it.
    if system::handles(format) {
        let animated = matches!(format, Format::Gif | Format::Tiff);
        let listed = system::images(path, animated);
        if listed.is_err() && !own_decoder(format) {
            return Err(format!("此系统无法解码 {}", format.name()));
        }
        if let Ok(images) = listed {
            let palette = source::with_headers(path, |input| {
                let mut head = Vec::with_capacity(64 << 10);
                std::io::Read::read_to_end(&mut std::io::Read::take(input, 64 << 10), &mut head)
                    .map_err(|error| error.to_string())?;
                Ok(palette::color_count(&head, format))
            })
            .unwrap_or(None);
            return Ok(if animated {
                frames(images, palette)
            } else {
                images
                    .into_iter()
                    .map(|(size, orientation)| {
                        Item::new(format, size, palette, Position::Single).oriented(orientation)
                    })
                    .collect()
            });
        }
    }
    if format == Format::Pdf {
        return Ok(pdf::images(path)?
            .into_iter()
            .map(|bitmap| {
                Item::new(
                    format,
                    (bitmap.width, bitmap.height),
                    None,
                    Position::Page {
                        page: bitmap.page,
                        image: bitmap.ordinal,
                    },
                )
            })
            .collect());
    }
    if !own_decoder(format) {
        return Err(format!("此系统无法解码 {}", format.name()));
    }
    if !matches!(
        format,
        Format::Png
            | Format::Jpeg
            | Format::WebP
            | Format::Bmp
            | Format::Tga
            | Format::Ico
            | Format::Exr
            | Format::Hdr
            | Format::Psd
    ) {
        let data = source::read(path)?;
        let upright_one = |size| vec![Item::new(format, size, None, Position::Single)];
        return Ok(match format {
            #[cfg(not(target_vendor = "apple"))]
            Format::Gif => frames(
                upright(raster::gif_frames(&data)?),
                palette::color_count(&data, format),
            ),
            #[cfg(not(target_vendor = "apple"))]
            Format::Tiff => frames(
                crate::tiff::dimensions(&data)?,
                palette::color_count(&data, format),
            ),
            #[cfg(not(target_vendor = "apple"))]
            Format::Jpeg2000 => upright_one(jpeg2000::dimensions(&data)?),
            Format::Jbig2 => frames(upright(jbig2::dimensions(&data)?), None),
            Format::JpegXl => upright_one(jxl::dimensions(&data)?),
            Format::Avif => upright_one(avif::dimensions(&data)?),
            Format::Dwg => {
                let (size, preview_only) = dwg::dimensions(&data)?;
                let mut item = Item::new(format, size, None, Position::Single);
                item.preview_only = preview_only;
                vec![item]
            }
            _ => return Err(format!("此系统无法解码 {}", format.name())),
        });
    }
    // Still images: headers only, so listing a folder never decodes pixels.
    source::with_headers(path, |input| {
        let mut head = Vec::with_capacity(64 << 10);
        std::io::Read::read_to_end(&mut std::io::Read::take(&mut *input, 64 << 10), &mut head)
            .map_err(|error| error.to_string())?;
        input.rewind().map_err(|error| error.to_string())?;
        let palette = palette::color_count(&head, format);
        #[cfg(not(target_vendor = "apple"))]
        if format == Format::Psd {
            return Ok(vec![Item::new(
                format,
                psd::dimensions(&head)?,
                palette,
                Position::Single,
            )]);
        }
        let (size, orientation) = raster::dimensions(input, format)?;
        Ok(vec![
            Item::new(format, size, palette, Position::Single).oriented(orientation)
        ])
    })
}

/// The full content of an item that [`decode`] shows only as a stored
/// preview ([`Item::preview_only`]): the DWG drawing rendered. Slow.
pub fn decode_detail(path: &Path, item: &Item, control: &dyn Cancel) -> Result<RgbaImage, String> {
    control.check()?;
    match item.format {
        Format::Dwg => dwg::decode_detail(&source::read(path)?),
        _ => decode(path, item, control),
    }
}

/// Decode one item returned by [`items`] into RGBA8 in stored orientation.
/// Apply [`Item::orientation`] with [`orient`] to display it upright.
/// Runs on the calling thread; callers choose the worker pool. `control` is
/// polled between stages.
pub fn decode(path: &Path, item: &Item, control: &dyn Cancel) -> Result<RgbaImage, String> {
    control.check()?;
    if system::handles(item.format) {
        match system::decode(path, item.frame()) {
            Ok(image) => {
                control.check()?;
                return Ok(image);
            }
            Err(error) if !own_decoder(item.format) => return Err(error),
            Err(_) => {}
        }
    }
    let image = match (item.format, item.position) {
        (Format::Pdf, Position::Page { page, image }) => {
            pdf::decode(path, page, image, control)?.into_rgba8()
        }
        (format, position) => {
            let data = source::read(path)?;
            match (format, position) {
                #[cfg(not(target_vendor = "apple"))]
                (Format::Gif, Position::Frame(index)) => raster::gif_frame(&data, index),
                #[cfg(not(target_vendor = "apple"))]
                (Format::Tiff, Position::Frame(index)) => crate::tiff::decode(&data, index),
                #[cfg(not(target_vendor = "apple"))]
                (Format::Jpeg2000, Position::Single) => jpeg2000::decode(&data, control),
                #[cfg(not(target_vendor = "apple"))]
                (Format::Psd, Position::Single) => psd::decode(&data, control),
                (Format::Jbig2, Position::Frame(index)) => jbig2::decode(&data, index),
                (Format::JpegXl, Position::Single) => jxl::decode(&data, control),
                (Format::Avif, Position::Single) => avif::decode(&data, control),
                (Format::Dwg, Position::Single) => dwg::decode(&data),
                (format, Position::Single) if own_decoder(format) => raster::decode(&data, format),
                _ => Err("图片位置与格式不匹配".into()),
            }?
        }
    };
    control.check()?;
    Ok(image)
}

#[cfg(test)]
mod tests;
