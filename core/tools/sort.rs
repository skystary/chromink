//! Quick sort: five target folders; moving the current file into one is
//! undoable. An application tool working on files, not pixels.
use crate::storage;
use std::path::{Path, PathBuf};

pub const SLOTS: usize = 5;

#[derive(Default)]
pub struct Sort {
    pub folders: [Option<PathBuf>; SLOTS],
    undo: Vec<(PathBuf, PathBuf)>,
}

/// A name in `destination` that does not exist yet for `source`.
fn free_target(destination: &Path, source: &Path) -> PathBuf {
    let name = source.file_name().unwrap_or_default();
    let mut target = destination.join(name);
    let stem = Path::new(name)
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".into());
    let extension = Path::new(name)
        .extension()
        .map(|value| value.to_string_lossy().into_owned());
    let mut serial = 1;
    while target.exists() {
        let file = match &extension {
            Some(extension) => format!("{stem}_{serial}.{extension}"),
            None => format!("{stem}_{serial}"),
        };
        target = destination.join(file);
        serial += 1;
    }
    target
}

impl Sort {
    /// Move `source` into slot `slot`'s folder. Returns the folder.
    pub fn move_into(&mut self, slot: usize, source: &Path) -> Result<PathBuf, String> {
        let destination = self.folders[slot].clone().ok_or("请先为该方格选择文件夹")?;
        let target = free_target(&destination, source);
        storage::move_file(source, &target).map_err(|error| format!("无法移动：{error}"))?;
        self.undo.push((source.to_path_buf(), target));
        Ok(destination)
    }

    /// Move the last moved file back. Returns its original path.
    pub fn undo(&mut self) -> Result<PathBuf, String> {
        let (original, moved) = self.undo.last().ok_or("没有可撤销的移动")?;
        storage::move_file(moved, original).map_err(|error| format!("无法撤销移动：{error}"))?;
        let original = original.clone();
        self.undo.pop();
        Ok(original)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn undo_preserves_a_replacement_file_and_can_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("photo.png");
        let folder = dir.path().join("sorted");
        fs::create_dir(&folder).unwrap();
        fs::write(&source, b"original").unwrap();
        let mut sort = Sort::default();
        sort.folders[0] = Some(folder.clone());
        sort.move_into(0, &source).unwrap();
        fs::write(&source, b"new").unwrap();
        assert!(sort.undo().is_err());
        assert_eq!(fs::read(&source).unwrap(), b"new");
        assert_eq!(fs::read(folder.join("photo.png")).unwrap(), b"original");
        fs::remove_file(&source).unwrap();
        assert_eq!(sort.undo().unwrap(), source);
        assert_eq!(fs::read(&source).unwrap(), b"original");
        assert!(!folder.join("photo.png").exists());
    }
}
