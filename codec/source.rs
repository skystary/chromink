//! Byte access for every input path: a file on disk or a ZIP member's
//! virtual path. Decoders only see bytes, so they never care which.
use crate::{archive, format};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Size and modification time; identifies one version of a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub bytes: u64,
    pub modified: Option<SystemTime>,
}

pub(crate) fn stamp(path: &Path) -> Result<Stamp, String> {
    if let Some((archive, member)) = archive::split(path) {
        let (bytes, modified) = archive::stat(archive, &member)?;
        return Ok(Stamp { bytes, modified });
    }
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    Ok(Stamp {
        bytes: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

/// The whole source, refused when larger than the memory budget.
pub(crate) fn read(path: &Path) -> Result<Vec<u8>, String> {
    if let Some((archive, member)) = archive::split(path) {
        return archive::read(archive, &member);
    }
    crate::limits::read_file(path)
}

/// Bytes of a member inflated to read headers without the whole image.
const HEADER_BYTES: usize = 256 << 10;

/// Run `parse` over the start of the source: a buffered file reader for
/// files, a 256 KB prefix for archive members, retried on the whole member
/// when the headers run past the prefix.
pub(crate) fn with_headers<T>(
    path: &Path,
    parse: impl Fn(&mut dyn ReadSeek) -> Result<T, String>,
) -> Result<T, String> {
    if let Some((archive, member)) = archive::split(path) {
        let head = archive::head(archive, &member, HEADER_BYTES)?;
        if let Ok(value) = parse(&mut std::io::Cursor::new(&head)) {
            return Ok(value);
        }
        return parse(&mut std::io::Cursor::new(archive::read(archive, &member)?));
    }
    let file = File::open(path).map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
    parse(&mut std::io::BufReader::new(file))
}

/// Object-safe `BufRead + Seek`.
pub(crate) trait ReadSeek: std::io::BufRead + Seek {}
impl<T: std::io::BufRead + Seek> ReadSeek for T {}

/// Detect the format from content; see [`format::sniff`].
pub(crate) fn sniff(path: &Path) -> Option<format::Format> {
    let hint = path.extension().and_then(|extension| extension.to_str());
    if let Some((archive, member)) = archive::split(path) {
        let head = archive::head(archive, &member, format::SNIFF_BYTES).ok()?;
        return format::sniff(&head, &[], hint);
    }
    let mut file = File::open(path).ok()?;
    let mut head = Vec::with_capacity(format::SNIFF_BYTES);
    (&mut file)
        .take(format::SNIFF_BYTES as u64)
        .read_to_end(&mut head)
        .ok()?;
    let mut tail = [0u8; 26];
    let tail = match file.seek(SeekFrom::End(-26)) {
        Ok(_) if file.read_exact(&mut tail).is_ok() => &tail[..],
        _ => &[],
    };
    format::sniff(&head, tail, hint)
}

/// Whether `path` is a QuickTime movie (`ftyp` brand `qt  `), judged by
/// content.
pub(crate) fn is_quicktime(path: &Path) -> bool {
    let mut head = [0u8; 12];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut head))
        .is_ok()
        && &head[4..12] == b"ftypqt  "
}

/// The file on disk holding `path`: the path itself, or its ZIP archive.
pub(crate) fn host(path: &Path) -> PathBuf {
    archive::split(path)
        .map(|(archive, _)| archive.to_path_buf())
        .unwrap_or_else(|| path.to_path_buf())
}
