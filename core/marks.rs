//! Files marked for deletion, kept apart from file state so discarding a
//! file's changes never unmarks it.
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Marks {
    marked: HashSet<PathBuf>,
}

impl Marks {
    /// Toggle the mark. Returns whether the file is now marked.
    pub fn toggle(&mut self, path: &Path) -> bool {
        if self.marked.remove(path) {
            false
        } else {
            self.marked.insert(path.to_path_buf());
            true
        }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.marked.contains(path)
    }

    pub fn remove(&mut self, path: &Path) {
        self.marked.remove(path);
    }

    /// Marked files, sorted.
    pub fn paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = self.marked.iter().cloned().collect();
        paths.sort();
        paths
    }

    pub fn is_empty(&self) -> bool {
        self.marked.is_empty()
    }

    pub fn len(&self) -> usize {
        self.marked.len()
    }
}
