//! Every file the application writes goes through here: images, SVG and the
//! settings file. Writes are atomic and verified:
//!
//! 1. write to a temporary file in the target folder and flush it to disk;
//! 2. read it back and compare with the intended bytes;
//! 3. move it into place (rename, so readers never see a partial file);
//! 4. check the final file's length.
//!
//! A failure at any step leaves the previous file untouched and reports it.
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// What to do when the target exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existing {
    Replace,
    Fail,
}

fn verify(file: &mut std::fs::File, bytes: &[u8]) -> Result<(), String> {
    use std::io::Seek;
    file.rewind().map_err(|error| error.to_string())?;
    let mut buffer = [0; 64 << 10];
    for expected in bytes.chunks(buffer.len()) {
        let chunk = &mut buffer[..expected.len()];
        file.read_exact(chunk).map_err(|e| e.to_string())?;
        if chunk != expected {
            return Err("写入后校验失败：磁盘内容与数据不一致".into());
        }
    }
    if file.read(&mut buffer[..1]).map_err(|e| e.to_string())? != 0 {
        return Err("写入后校验失败：文件长度不一致".into());
    }
    Ok(())
}

/// Write `bytes` to `path`, verified (see the module notes). `modified`
/// sets the file's modification time (keeping the source's on overwrite).
pub fn write(
    path: &Path,
    bytes: &[u8],
    existing: Existing,
    modified: Option<SystemTime>,
) -> Result<(), String> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let fail = |error: &dyn std::fmt::Display| format!("无法写入 {}：{error}", path.display());
    let mut temporary = tempfile::Builder::new()
        .prefix(".chromink-")
        .tempfile_in(directory)
        .map_err(|error| fail(&error))?;
    let file = temporary.as_file_mut();
    file.write_all(bytes).map_err(|error| fail(&error))?;
    file.sync_all().map_err(|error| fail(&error))?;
    verify(file, bytes).map_err(|error| fail(&error))?;
    if let Some(modified) = modified {
        let _ = file.set_modified(modified);
    }
    match existing {
        Existing::Replace => temporary
            .persist(path)
            .map(drop)
            .map_err(|e| fail(&e.error))?,
        Existing::Fail => temporary
            .persist_noclobber(path)
            .map(drop)
            .map_err(|e| fail(&e.error))?,
    }
    let length = std::fs::metadata(path).map_err(|error| fail(&error))?.len();
    if length != bytes.len() as u64 {
        return Err(fail(&"文件长度与数据不一致"));
    }
    Ok(())
}

/// Write `bytes` as `{name}.{extension}` in `directory`, numbering the name
/// (`{name}_1`, …) instead of overwriting. Returns the path written.
pub fn write_unique(
    directory: &Path,
    name: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(directory).map_err(|e| format!("无法创建保存目录：{e}"))?;
    let safe: String = name
        .chars()
        .take(160)
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    for serial in 0..100_000 {
        let file = if serial == 0 {
            format!("{safe}.{extension}")
        } else {
            format!("{safe}_{serial}.{extension}")
        };
        let path = directory.join(file);
        if path.exists() {
            continue;
        }
        match write(&path, bytes, Existing::Fail, None) {
            Ok(()) => return Ok(path),
            // Lost a race with another writer: try the next name.
            Err(_) if path.exists() => continue,
            Err(error) => return Err(error),
        }
    }
    Err("保存文件重名过多，请另存为".into())
}

/// Move without replacing an existing target, including across volumes.
pub fn move_file(source: &Path, target: &Path) -> Result<(), String> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use rustix::fs::{renameat_with, RenameFlags, CWD};
        use rustix::io::Errno;
        match renameat_with(CWD, source, CWD, target, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            Err(Errno::XDEV | Errno::NOTSUP | Errno::NOSYS | Errno::INVAL) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    match std::fs::hard_link(source, target) {
        Ok(()) => return finish_move(source, target),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(error.to_string())
        }
        Err(_) => {}
    }
    let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let modified = std::fs::metadata(source)
        .and_then(|metadata| metadata.modified())
        .ok();
    write(target, &bytes, Existing::Fail, modified)?;
    finish_move(source, target)
}

fn finish_move(source: &Path, target: &Path) -> Result<(), String> {
    std::fs::remove_file(source).map_err(|error| {
        let _ = std::fs::remove_file(target);
        error.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_checks_partial_last_chunks_and_trailing_bytes() {
        let mut file = tempfile::tempfile().unwrap();
        let mut data = vec![7; (64 << 10) + 3];
        file.write_all(&data).unwrap();
        assert!(verify(&mut file, &data).is_ok());
        assert!(verify(&mut file, &data[..data.len() - 1]).is_err());
        *data.last_mut().unwrap() = 8;
        assert!(verify(&mut file, &data).is_err());
        data.push(9);
        assert!(verify(&mut file, &data).is_err());
    }

    #[test]
    fn writes_verify_and_never_clobber_unique_names() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("a.bin");
        write(&path, b"first", Existing::Replace, None).unwrap();
        write(&path, b"second", Existing::Replace, None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert!(write(&path, b"third", Existing::Fail, None).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        let unique = write_unique(directory.path(), "a", "bin", b"x").unwrap();
        assert_eq!(unique.file_name().unwrap(), "a_1.bin");
        // No temporary files are left behind.
        let names: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
    }
}
