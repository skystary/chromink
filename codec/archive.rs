//! Archives read in place: ZIP, RAR (1.3–7) and 7z. Members are addressed
//! by virtual paths (`<archive>/<member>`), decoded straight into memory and
//! never extracted to disk. Only reading is supported.
//!
//! ZIP: the `zip` crate parses the directory, member data is inflated by
//! [`crate::deflate`] and checked against its CRC. RAR and 7z members are
//! decoded by `rars` and `sevenz-rust2`; listing streams the archive once and
//! keeps the first bytes of every member for format sniffing, so solid
//! archives are not decoded once per member.
use crate::limits::memory_budget;
use crate::{deflate, format};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};
use zip::{CompressionMethod, ZipArchive};

const MAX_MEMBERS: usize = 4096;
const MAX_CACHED: usize = 4;

/// The supported archive containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Zip,
    Rar,
    SevenZ,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Rar => "RAR",
            Self::SevenZ => "7z",
        }
    }
}

/// Container by signature: ZIP local header/end record, RAR 1.5–7, 7z.
pub(crate) fn kind(head: &[u8]) -> Option<Kind> {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        Some(Kind::Zip)
    } else if head.starts_with(b"Rar!\x1a\x07") || head.starts_with(b"RE~^") {
        Some(Kind::Rar)
    } else if head.starts_with(b"7z\xbc\xaf\x27\x1c") {
        Some(Kind::SevenZ)
    } else {
        None
    }
}

struct Member {
    /// Index in the container's own entry order.
    index: usize,
    /// Name as stored, used for 7z lookups.
    raw: String,
    size: u64,
    encrypted: bool,
}

enum Reader {
    Zip(ZipArchive<BufReader<File>>),
    Rar(rars::Archive),
    SevenZ(Box<sevenz_rust2::ArchiveReader<File>>),
}

struct Archive {
    path: PathBuf,
    bytes: u64,
    modified: Option<SystemTime>,
    kind: Kind,
    /// Sanitised relative member path → entry.
    members: HashMap<PathBuf, Member>,
    /// First bytes of every member (RAR/7z), filled on first listing.
    heads: Option<HashMap<PathBuf, Vec<u8>>>,
    /// The most recently decoded member; viewing one image reads it several
    /// times (listing, decoding, information).
    last: Option<(PathBuf, Arc<Vec<u8>>)>,
    reader: Reader,
}

static ARCHIVES: OnceLock<Mutex<Vec<Arc<Mutex<Archive>>>>> = OnceLock::new();

fn lock<T>(mutex: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, String> {
    mutex.lock().map_err(|_| "压缩包缓存锁不可用".into())
}

fn open(path: &Path) -> Result<Arc<Mutex<Archive>>, String> {
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    let modified = metadata.modified().ok();
    let mut cache = lock(ARCHIVES.get_or_init(|| Mutex::new(Vec::new())))?;
    if let Some(index) = cache.iter().position(|archive| {
        archive.lock().is_ok_and(|archive| {
            archive.path == path && archive.bytes == metadata.len() && archive.modified == modified
        })
    }) {
        let archive = cache.remove(index);
        cache.push(archive.clone());
        return Ok(archive);
    }
    let mut head = [0u8; 8];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut head))
        .map_err(|error| error.to_string())?;
    let kind = kind(&head).ok_or("不是受支持的压缩包")?;
    let (reader, entries) = match kind {
        Kind::Zip => open_zip(path)?,
        Kind::Rar => open_rar(path)?,
        Kind::SevenZ => open_7z(path)?,
    };
    let mut members = HashMap::new();
    for member in entries {
        if let Some(name) = enclosed(&member.raw) {
            members.entry(name).or_insert(member);
        }
    }
    let archive = Arc::new(Mutex::new(Archive {
        path: path.to_owned(),
        bytes: metadata.len(),
        modified,
        kind,
        members,
        heads: None,
        last: None,
        reader,
    }));
    cache.retain(|cached| cached.lock().is_ok_and(|cached| cached.path != path));
    cache.push(archive.clone());
    if cache.len() > MAX_CACHED {
        cache.remove(0);
    }
    Ok(archive)
}

fn open_zip(path: &Path) -> Result<(Reader, Vec<Member>), String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut zip =
        ZipArchive::new(BufReader::new(file)).map_err(|error| format!("无法读取 ZIP：{error}"))?;
    let mut members = Vec::new();
    for index in 0..zip.len() {
        let Ok(entry) = zip.by_index_raw(index) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(raw) = entry.name().map(|name| name.into_owned()) else {
            continue;
        };
        members.push(Member {
            index,
            raw,
            size: entry.size(),
            encrypted: entry.encrypted(),
        });
    }
    Ok((Reader::Zip(zip), members))
}

fn open_rar(path: &Path) -> Result<(Reader, Vec<Member>), String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let archive =
        rars::ArchiveReader::read_reader(file).map_err(|error| format!("无法读取 RAR：{error}"))?;
    let members = archive
        .members()
        .enumerate()
        .filter(|(_, member)| !member.meta.is_directory && !member.meta.is_redirection)
        .map(|(index, member)| Member {
            index,
            raw: String::from_utf8_lossy(&member.meta.name).into_owned(),
            size: member.meta.unpacked_size,
            encrypted: member.meta.is_encrypted,
        })
        .collect();
    Ok((Reader::Rar(archive), members))
}

fn open_7z(path: &Path) -> Result<(Reader, Vec<Member>), String> {
    let reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
        .map_err(|error| format!("无法读取 7z：{error}"))?;
    let members = reader
        .archive()
        .files
        .iter()
        .enumerate()
        .filter(|(_, entry)| !entry.is_directory && entry.has_stream)
        .map(|(index, entry)| Member {
            index,
            raw: entry.name.clone(),
            size: entry.size,
            encrypted: false,
        })
        .collect();
    Ok((Reader::SevenZ(Box::new(reader)), members))
}

/// Relative path of a member name, rejecting absolute and escaping names.
fn enclosed(name: &str) -> Option<PathBuf> {
    if name.contains('\0') || name.ends_with('/') {
        return None;
    }
    let mut path = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            part if part.contains(':') => return None,
            part => path.push(part),
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// macOS Finder metadata that is never an image.
fn is_resource_fork(member: &Path) -> bool {
    member.components().any(|part| {
        let part = part.as_os_str().to_string_lossy();
        part == "__MACOSX" || part.starts_with("._")
    })
}

type SharedBytes = Arc<Mutex<Vec<u8>>>;

/// Keeps the first `limit` bytes written to it.
struct Head {
    data: SharedBytes,
    limit: usize,
}

impl Write for Head {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut data) = self.data.lock() {
            let room = self.limit.saturating_sub(data.len());
            data.extend_from_slice(&bytes[..room.min(bytes.len())]);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Archive {
    fn member(&self, member: &Path) -> Result<&Member, String> {
        let entry = self.members.get(member).ok_or("压缩包中找不到该图片")?;
        if entry.encrypted {
            return Err("不支持加密的压缩包成员".into());
        }
        Ok(entry)
    }

    /// Whole member, size-checked (and CRC-checked by every backend).
    fn read(&mut self, member: &Path) -> Result<Arc<Vec<u8>>, String> {
        if let Some((cached, data)) = &self.last {
            if cached == member {
                return Ok(data.clone());
            }
        }
        let entry = self.member(member)?;
        let (index, size, raw) = (entry.index, entry.size, entry.raw.clone());
        let budget = memory_budget();
        if size > budget as u64 {
            return Err("压缩包中的图片超过当前内存预算".into());
        }
        let kind = self.kind;
        let data = match &mut self.reader {
            Reader::Zip(zip) => read_zip(zip, index, None)?,
            Reader::Rar(archive) => {
                let options =
                    rars::ArchiveReadOptions::new().with_max_member_output_bytes(budget as u64);
                archive
                    .read_member_at_with_options(index, options)
                    .map_err(|error| format!("无法解压 RAR：{error}"))?
                    .ok_or("RAR 成员没有数据")?
            }
            Reader::SevenZ(reader) => reader
                .read_file(&raw)
                .map_err(|error| format!("无法解压 7z：{error}"))?,
        };
        if data.len() as u64 != size {
            return Err(format!("{} 成员损坏：长度不一致", kind.name()));
        }
        let data = Arc::new(data);
        self.last = Some((member.to_path_buf(), data.clone()));
        Ok(data)
    }

    /// First `limit` bytes of a member.
    fn head(&mut self, member: &Path, limit: usize) -> Result<Vec<u8>, String> {
        let index = self.member(member)?.index;
        if let Reader::Zip(zip) = &mut self.reader {
            return read_zip(zip, index, Some(limit));
        }
        if limit <= format::SNIFF_BYTES {
            if let Some(head) = self.heads()?.get(member) {
                return Ok(head[..head.len().min(limit)].to_vec());
            }
        }
        let data = self.read(member)?;
        Ok(data[..data.len().min(limit)].to_vec())
    }

    /// Sniffing prefixes of every RAR/7z member, decoded in one pass.
    fn heads(&mut self) -> Result<&HashMap<PathBuf, Vec<u8>>, String> {
        if self.heads.is_none() {
            let mut heads = HashMap::new();
            match &mut self.reader {
                Reader::Zip(_) => {}
                Reader::Rar(archive) => {
                    let names: HashMap<String, PathBuf> = self
                        .members
                        .iter()
                        .map(|(path, member)| (member.raw.clone(), path.clone()))
                        .collect();
                    let collected = Arc::new(Mutex::new(Vec::<(String, SharedBytes)>::new()));
                    let sink = collected.clone();
                    // Errors only cut the listing short; members already seen stay.
                    let _ = archive.extract_to(None, move |meta| {
                        let data = Arc::new(Mutex::new(Vec::new()));
                        if let Ok(mut sink) = sink.lock() {
                            let name = String::from_utf8_lossy(&meta.name).into_owned();
                            sink.push((name, data.clone()));
                        }
                        Ok(Box::new(Head {
                            data,
                            limit: format::SNIFF_BYTES,
                        }))
                    });
                    for (name, data) in lock(&collected)?.iter() {
                        if let (Some(path), Ok(data)) = (names.get(name), data.lock()) {
                            heads.insert(path.clone(), data.clone());
                        }
                    }
                }
                Reader::SevenZ(reader) => {
                    let names: HashMap<String, PathBuf> = self
                        .members
                        .iter()
                        .map(|(path, member)| (member.raw.clone(), path.clone()))
                        .collect();
                    let _ = reader.for_each_entries(|entry, data| {
                        if let Some(path) = names.get(&entry.name) {
                            let mut head = Vec::new();
                            data.take(format::SNIFF_BYTES as u64)
                                .read_to_end(&mut head)?;
                            heads.insert(path.clone(), head);
                        }
                        Ok(true)
                    });
                }
            }
            self.heads = Some(heads);
        }
        Ok(self.heads.as_ref().unwrap())
    }
}

fn read_zip(
    zip: &mut ZipArchive<BufReader<File>>,
    index: usize,
    limit: Option<usize>,
) -> Result<Vec<u8>, String> {
    let entry = zip
        .by_index_raw(index)
        .map_err(|error| format!("无法读取 ZIP：{error}"))?;
    let (size, crc, method) = (entry.size(), entry.crc32(), entry.compression());
    let cap = limit.unwrap_or(size as usize).min(memory_budget());
    let data = if method == CompressionMethod::STORE {
        let mut data = Vec::new();
        entry
            .take(cap as u64)
            .read_to_end(&mut data)
            .map_err(|error| format!("无法读取 ZIP：{error}"))?;
        data
    } else if method == CompressionMethod::DEFLATE {
        match limit {
            Some(limit) => deflate::inflate_raw_prefix(entry, limit)?,
            None => deflate::inflate_raw(entry, cap)?,
        }
    } else {
        return Err("不支持此 ZIP 压缩方式，仅支持存储和 Deflate".into());
    };
    if limit.is_none() && deflate::crc32(&[&data]) != crc {
        return Err("ZIP 成员损坏：校验和不一致".into());
    }
    Ok(data)
}

/// Split a virtual path into its archive file and member path.
pub(crate) fn split(path: &Path) -> Option<(&Path, PathBuf)> {
    if path.is_file() {
        return None;
    }
    let archive = path
        .ancestors()
        .skip(1)
        .find(|ancestor| ancestor.is_file())?;
    let member = path.strip_prefix(archive).ok()?.to_path_buf();
    is_archive(archive).then_some((archive, member))
}

/// Whether `path` is a supported archive on disk.
pub(crate) fn is_archive(path: &Path) -> bool {
    let mut head = [0u8; 8];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut head))
        .is_ok()
        && kind(&head).is_some()
}

/// Whole member.
pub(crate) fn read(archive: &Path, member: &Path) -> Result<Vec<u8>, String> {
    let archive = open(archive)?;
    let data = lock(&archive)?.read(member)?;
    Ok(data.as_ref().clone())
}

/// First `limit` bytes of a member, for sniffing and headers.
pub(crate) fn head(archive: &Path, member: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let archive = open(archive)?;
    let mut archive = lock(&archive)?;
    archive.head(member, limit)
}

/// Uncompressed size and archive timestamp of a member.
pub(crate) fn stat(archive: &Path, member: &Path) -> Result<(u64, Option<SystemTime>), String> {
    let archive = open(archive)?;
    let archive = lock(&archive)?;
    let entry = archive.members.get(member).ok_or("压缩包中找不到该图片")?;
    Ok((entry.size, archive.modified))
}

/// Virtual paths of every decodable member, in entry order.
pub(crate) fn members(path: &Path) -> Result<Vec<PathBuf>, String> {
    let shared = open(path)?;
    let mut archive = lock(&shared)?;
    let mut names: Vec<(usize, PathBuf)> = archive
        .members
        .iter()
        .filter(|(member, entry)| !is_resource_fork(member) && !entry.encrypted)
        .map(|(member, entry)| (entry.index, member.clone()))
        .collect();
    names.sort_unstable();
    let mut found = Vec::new();
    let mut total = 0u64;
    for (_, member) in names {
        let Ok(head) = archive.head(&member, format::SNIFF_BYTES) else {
            continue;
        };
        let hint = member.extension().and_then(|extension| extension.to_str());
        if format::sniff(&head, &[], hint).is_none() {
            continue;
        }
        total += archive.members[&member].size;
        if total > 2 << 30 {
            return Err("压缩包中图片解压后超过 2 GB".into());
        }
        found.push(path.join(member));
        if found.len() > MAX_MEMBERS {
            return Err(format!("压缩包中图片超过 {MAX_MEMBERS} 个"));
        }
    }
    if found.is_empty() {
        let kind = archive.kind.name();
        return Err(format!("{kind} 中没有受支持的图片"));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_names_cannot_escape() {
        assert_eq!(enclosed("a/b.png"), Some(PathBuf::from("a").join("b.png")));
        assert_eq!(enclosed("./a.png"), Some(PathBuf::from("a.png")));
        assert_eq!(enclosed("../a.png"), None);
        assert_eq!(enclosed("C:/a.png"), None);
        assert_eq!(enclosed("dir/"), None);
        assert!(is_resource_fork(Path::new("__MACOSX/a.png")));
        assert!(is_resource_fork(Path::new("dir/._a.png")));
    }
}
