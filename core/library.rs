//! Files the application pages through: folder and archive listings,
//! imports, gallery scans and moves. Format detection, archives and metadata
//! live in `chromink-codec`.
use crate::{control::WorkControl, parallel::Parallelism};
use chromink_codec as codec;
use std::path::{Path, PathBuf};

/// Decoding, preview and export share one worker pool across the session.
pub fn workers() -> &'static Parallelism {
    static WORKERS: std::sync::LazyLock<Parallelism> = std::sync::LazyLock::new(|| {
        Parallelism::new(std::thread::available_parallelism().map_or(1, usize::from))
    });
    &WORKERS
}

#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub item: codec::Item,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// The movie of a Live Photo, when one sits beside the file.
    pub live: Option<PathBuf>,
}

impl Entry {
    /// Identity of this image across reloads: file path plus position.
    pub fn key(&self) -> (PathBuf, codec::Position) {
        (self.path.clone(), self.item.position())
    }

    pub fn load(&self) -> Result<image::RgbaImage, String> {
        self.decode(false, &WorkControl::unlimited())
    }

    pub(crate) fn decode(
        &self,
        detail: bool,
        control: &WorkControl,
    ) -> Result<image::RgbaImage, String> {
        control.check()?;
        crate::control::memory_budget();
        let decode = if detail {
            codec::decode_detail
        } else {
            codec::decode
        };
        workers().install(|| decode(&self.path, &self.item, control))
    }
    /// Whether [`Entry::load`] gives only a preview stored in the file.
    pub fn preview_only(&self) -> bool {
        self.item.preview_only()
    }
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
    /// Zero-based PDF page and image index, when the entry comes from a PDF.
    pub fn page(&self) -> Option<(u32, u32)> {
        Some((self.item.page()?, self.item.image()?))
    }
    /// Zero-based frame or page index for GIF/TIFF/JBIG2 entries.
    pub fn frame(&self) -> Option<u32> {
        self.item.frame()
    }
    /// Whether the entry is read from inside an archive (ZIP, RAR, 7z). Such entries can
    /// be viewed and exported, but not deleted, moved or overwritten.
    pub fn in_archive(&self) -> bool {
        codec::is_archive_member(&self.path)
    }
}

/// Whether `path` is a decodable image, judged by content.
pub fn input_supported(path: &Path) -> bool {
    codec::supports(path)
}

pub fn import_path(path: &Path) -> Result<Vec<Entry>, String> {
    crate::control::memory_budget();
    if !input_supported(path) {
        return Err("不支持的文件格式".into());
    }
    let path = if codec::is_archive_member(path) {
        path.to_path_buf()
    } else {
        std::fs::canonicalize(path).map_err(|error| error.to_string())?
    };
    let bytes = codec::file_size(&path);
    let live = codec::live_photo_video(&path);
    let mut entries = Vec::new();
    for item in codec::items(&path)? {
        entries.push(Entry {
            path: path.clone(),
            width: item.upright_size().0,
            height: item.upright_size().1,
            item,
            bytes,
            live: live.clone(),
        });
    }
    Ok(entries)
}

const MAX_FOLDER_FILES: usize = 4096;

/// ASCII natural ordering without integer overflow or lossy path conversion.
pub fn system_name_cmp(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn digits<'a>(input: &mut &'a [u8]) -> &'a [u8] {
        let end = input
            .iter()
            .position(|b| !b.is_ascii_digit())
            .unwrap_or(input.len());
        let (number, rest) = input.split_at(end);
        *input = rest;
        &number[number.iter().take_while(|&&b| b == b'0').count()..]
    }
    let (mut left, mut right) = (a.as_encoded_bytes(), b.as_encoded_bytes());
    while let (Some(&x), Some(&y)) = (left.first(), right.first()) {
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (l, r) = (digits(&mut left), digits(&mut right));
            l.len().cmp(&r.len()).then_with(|| l.cmp(r))
        } else {
            left = &left[1..];
            right = &right[1..];
            x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

pub fn folder_image_paths(path: &Path) -> Result<Vec<PathBuf>, String> {
    let path = std::fs::canonicalize(path).map_err(|error| error.to_string())?;
    let directory = if path.is_dir() {
        path.as_path()
    } else {
        path.parent().ok_or("文件没有所在文件夹")?
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).map_err(|error| error.to_string())? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path.is_file() && input_supported(&path) {
            files.push(path);
        }
    }
    files.sort_by(|left, right| {
        system_name_cmp(
            left.file_name().unwrap_or_default(),
            right.file_name().unwrap_or_default(),
        )
        .then_with(|| left.cmp(right))
    });
    if files.len() > MAX_FOLDER_FILES {
        return Err(format!("文件夹中受支持的图片超过 {MAX_FOLDER_FILES} 个"));
    }
    Ok(files)
}

/// Images inside a ZIP, RAR or 7z archive, as virtual paths in natural member order.
pub fn archive_image_paths(path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = codec::archive_members(path)?;
    paths.sort_by(|left, right| {
        system_name_cmp(left.as_os_str(), right.as_os_str()).then_with(|| left.cmp(right))
    });
    Ok(paths)
}

#[derive(Clone)]
pub struct GalleryItem {
    pub path: PathBuf,
    pub name: String,
}

pub struct GalleryListing {
    pub path: PathBuf,
    pub parent: Option<PathBuf>,
    pub folders: Vec<GalleryItem>,
    pub images: Vec<GalleryItem>,
}

pub fn gallery_name(path: &Path) -> String {
    path.file_name()
        .filter(|name| !name.is_empty())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

pub fn gallery_directory(path: &Path) -> Result<PathBuf, String> {
    let path = std::fs::canonicalize(path).map_err(|error| format!("无法打开文件夹：{error}"))?;
    if path.is_dir() {
        return Ok(path);
    }
    path.parent()
        .filter(|parent| parent.is_dir())
        .map(Path::to_path_buf)
        .ok_or_else(|| "文件所在文件夹不可用".into())
}

/// The saved gallery folder when still usable, else Pictures or home.
pub fn default_gallery_directory(saved: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(directory) = saved.and_then(|path| gallery_directory(&path).ok()) {
        return Ok(directory);
    }
    chromink_platform::picture_dir()
        .filter(|path| path.is_dir())
        .or_else(|| std::env::home_dir().filter(|path| path.is_dir()))
        .ok_or_else(|| "找不到可浏览的文件夹".into())
}

fn is_hidden_entry(path: &Path) -> bool {
    path.file_name()
        .map(|name| name.to_string_lossy().starts_with('.'))
        .unwrap_or(false)
}

pub fn scan_gallery(
    directory: &Path,
    show_hidden: bool,
) -> Result<(Vec<GalleryItem>, Vec<GalleryItem>), String> {
    let mut folders = Vec::new();
    let mut images = Vec::new();
    for entry in std::fs::read_dir(directory).map_err(|error| error.to_string())? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if is_hidden_entry(&path) && !show_hidden {
            continue;
        }
        if kind.is_dir() {
            folders.push(GalleryItem {
                path: path.clone(),
                name: gallery_name(&path),
            });
        } else if kind.is_file() && input_supported(&path) {
            images.push(GalleryItem {
                path: path.clone(),
                name: gallery_name(&path),
            });
        }
        if folders.len() + images.len() > MAX_FOLDER_FILES {
            return Err(format!("文件夹中的条目超过 {MAX_FOLDER_FILES} 个"));
        }
    }
    folders.sort_by(|left, right| {
        system_name_cmp(
            std::ffi::OsStr::new(&left.name),
            std::ffi::OsStr::new(&right.name),
        )
        .then_with(|| left.path.cmp(&right.path))
    });
    images.sort_by(|left, right| {
        system_name_cmp(
            std::ffi::OsStr::new(&left.name),
            std::ffi::OsStr::new(&right.name),
        )
        .then_with(|| left.path.cmp(&right.path))
    });
    Ok((folders, images))
}

pub fn gallery_listing(
    path: Option<&Path>,
    saved: Option<PathBuf>,
    show_hidden: bool,
) -> Result<GalleryListing, String> {
    let directory = match path {
        Some(path) => gallery_directory(path)?,
        None => default_gallery_directory(saved)?,
    };
    let (folders, images) = scan_gallery(&directory, show_hidden)?;
    Ok(GalleryListing {
        path: directory.clone(),
        parent: directory
            .parent()
            .filter(|parent| parent.is_dir())
            .map(Path::to_path_buf),
        folders,
        images,
    })
}

pub fn gallery_thumbnail(path: &Path, size: u32) -> Result<image::RgbaImage, String> {
    let mut entries = import_path(path)?;
    let entry = entries.remove(0);
    let image = entry.load()?;
    let factor = (size as f64 / image.width() as f64)
        .min(size as f64 / image.height() as f64)
        .min(1.0);
    Ok(crate::scale::scale(
        &image,
        (image.width() as f64 * factor).round().max(1.0) as u32,
        (image.height() as f64 * factor).round().max(1.0) as u32,
        crate::scale::Kernel::Area,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cmp::Ordering, ffi::OsStr};

    #[test]
    fn natural_order_handles_unbounded_digit_runs() {
        let compare = |a: &str, b: &str| system_name_cmp(OsStr::new(a), OsStr::new(b));
        assert_eq!(compare("图002A.png", "图2a.png"), Ordering::Equal);
        assert_eq!(compare("x0A", "x0b"), Ordering::Less);
        assert_eq!(
            compare(&"9".repeat(80), &format!("1{}", "0".repeat(80))),
            Ordering::Less
        );
        assert_eq!(compare("a.2", "a0"), Ordering::Less);
        assert_eq!(compare("x02", "x2a"), Ordering::Less);
    }

    #[test]
    fn repeated_operations_share_workers() {
        assert!(std::ptr::eq(workers(), workers()));
    }
}
