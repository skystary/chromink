//! Opening and paging: folders, archives, the gallery, deleting, marking,
//! rotating, undo and quick sort moves.
use super::{Controller, Leave};
use crate::{
    codec, config,
    document::{Document, Pixels},
    engine::{Job, Kind},
    library,
    mode::Mode,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

fn selection_item(entry: &library::Entry) -> Option<(u32, u32)> {
    entry
        .page()
        .or_else(|| entry.frame().map(|frame| (frame, u32::MAX)))
}

impl Controller {
    /// Open a file, folder (gallery) or archive.
    pub fn open_path(&mut self, path: &Path) {
        let item = self
            .entry
            .as_ref()
            .filter(|e| e.path == path)
            .and_then(selection_item);
        self.open_selected(path, item);
    }

    pub(super) fn open_selected(&mut self, path: &Path, item: Option<(u32, u32)>) {
        let host = codec::host_file(path);
        let member = path
            .strip_prefix(&host)
            .ok()
            .filter(|m| !m.as_os_str().is_empty());
        let host = match std::fs::canonicalize(&host) {
            Ok(path) => path,
            Err(error) => {
                self.note(format!("无法打开：{error}"), true);
                return;
            }
        };
        if host.is_dir() {
            self.open_gallery(Some(host));
            return;
        }
        let archive = codec::is_archive(&host);
        let listed = if archive {
            library::archive_image_paths(&host)
        } else {
            library::folder_image_paths(&host)
        };
        let paths = match listed {
            Ok(paths) => paths,
            Err(error) => {
                self.note(error, true);
                return;
            }
        };
        // An archive itself opens its first readable member. An explicit file
        // must never silently fall back to a different image in the folder.
        let target = if archive {
            member.map(|name| host.join(name))
        } else {
            Some(host)
        };
        let mut entries = Vec::new();
        let mut errors = Vec::new();
        for candidate in &paths {
            match library::import_path(candidate) {
                Ok(mut items) => entries.append(&mut items),
                Err(error) => errors.push(format!(
                    "{}: {error}",
                    candidate.file_name().unwrap_or_default().to_string_lossy()
                )),
            }
        }
        let matches = |entry: &library::Entry| target.as_ref().is_none_or(|p| entry.path == *p);
        let index = item
            .and_then(|item| {
                entries
                    .iter()
                    .position(|e| matches(e) && selection_item(e) == Some(item))
            })
            .or_else(|| entries.iter().position(matches));
        let Some(index) = index else {
            self.note(
                errors
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "无法打开所选图片".into()),
                true,
            );
            return;
        };
        if !archive {
            self.config.gallery_dir = entries[index].path.parent().map(Path::to_path_buf);
        }
        self.entries = entries;
        self.load_entry(index);
        if !errors.is_empty() {
            self.note(errors.join("；"), true);
        }
    }

    /// Show entry `index`. The current file's state stays in memory, so
    /// returning to it restores it; nothing is asked.
    pub fn load_entry(&mut self, index: usize) {
        self.keep_document();
        if self.entries.is_empty() {
            self.close_document();
            return;
        }
        let index = index.min(self.entries.len() - 1);
        let entry = self.entries[index].clone();
        self.index = index;
        self.entry = Some(entry.clone());
        self.host.set_title(&entry.name());
        self.options = self.config.options(&entry.path);
        self.clear_info();
        // The previous frame stays on screen until the new one is decoded.
        self.cancel(Kind::Preview);
        self.cancel(Kind::Trace);
        // Edits are made on the full content; a file with kept edits, or
        // opened in an editing mode, loads it straight away.
        let detail = entry.preview_only()
            && (self.actual_size
                || self.mode.uses_image_tools()
                || self.files.has_steps(&entry.key()));
        self.engine.submit(Job::Decode(entry, detail));
    }

    /// Load the full content of a preview-only image (a DWG's drawing in
    /// place of its stored thumbnail). The front end asks when the view is
    /// zoomed in past the fit; editing modes ask on entering. Returns
    /// whether a load started (the tools start when it arrives).
    pub fn want_detail(&mut self) -> bool {
        if !self.doc.as_ref().is_some_and(Document::is_preview_only) {
            return false;
        }
        let Some(entry) = self.entry.clone() else {
            return false;
        };
        // Commands wait for the full content: the document returns when it
        // is decoded, the frame on screen stays.
        self.keep_document();
        self.cancel(Kind::Preview);
        self.cancel(Kind::Trace);
        self.engine.submit(Job::Decode(entry, true));
        true
    }

    /// A decoded image becomes the open document, started like on entering
    /// the mode.
    pub(super) fn opened(&mut self, pixels: Pixels) {
        let Some(entry) = self.entry.clone() else {
            return;
        };
        let state = self.files.take(&entry.key());
        let mut doc = Document::from_pixels(entry, pixels, state);
        doc.adjust = self.adjust;
        doc.set_mode(self.mode);
        self.doc = Some(doc);
        self.refresh();
        self.trigger();
    }

    /// Hand the open file's state back to the file states.
    pub(super) fn keep_document(&mut self) {
        if let Some(doc) = self.doc.take() {
            let (key, state) = doc.into_state();
            self.files.put(key, state);
        }
    }

    /// Close the current image, keeping its file state.
    pub(super) fn close_document(&mut self) {
        self.keep_document();
        self.entry = None;
        self.clear_info();
        self.cancel(Kind::Decode);
        self.cancel(Kind::Preview);
        self.cancel(Kind::Trace);
        self.frame = None;
        self.frame_version += 1;
    }

    pub fn next_image(&mut self, direction: i32) {
        if self.entries.len() <= 1 {
            return;
        }
        let count = self.entries.len();
        let next = if direction > 0 {
            (self.index + 1) % count
        } else {
            (self.index + count - 1) % count
        };
        self.load_entry(next);
    }

    pub fn first_image(&mut self) {
        self.load_entry(0);
    }

    pub fn last_image(&mut self) {
        self.load_entry(self.entries.len().saturating_sub(1));
    }

    /// Turn the view (a quick operation; tracked only in tracking modes).
    pub fn rotate(&mut self, degrees: i32) {
        let tracked = self.tracked();
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        doc.rotate(degrees.rem_euclid(360) as u32, tracked);
        self.refresh();
    }

    pub fn undo(&mut self) {
        let tracked = self.tracked();
        if let Some(doc) = self.doc.as_mut() {
            doc.undo(tracked);
            self.refresh();
        }
    }

    pub fn redo(&mut self) {
        let tracked = self.tracked();
        if let Some(doc) = self.doc.as_mut() {
            doc.redo(tracked);
            self.refresh();
        }
    }

    /// Z: undo the last step of the current mode's tool if it has its own
    /// history (sort moves, correction corners), else the last operation.
    pub fn undo_step(&mut self) {
        if self.mode.has(crate::tools::Tool::Sort) {
            self.sort_undo();
            return;
        }
        let tracked = self.tracked();
        if let Some(doc) = self.doc.as_mut() {
            if crate::tools::correction::undo(doc, tracked) {
                self.refresh();
                return;
            }
        }
        self.undo();
    }

    /// Drop every operation of the open image.
    pub fn reset_operations(&mut self) {
        let tracked = self.tracked();
        if let Some(doc) = self.doc.as_mut() {
            doc.reset(tracked);
            self.refresh();
        }
    }

    /// Remove every page of a file in one pass. Only decode again if the
    /// displayed file disappeared. Files before it still shift its index.
    fn removed(&mut self, paths: &HashSet<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        for path in paths {
            self.files.forget(path);
            self.marks.remove(path);
        }
        let mut before = 0;
        let mut position = 0;
        self.entries.retain(|entry| {
            let keep = !paths.contains(&entry.path);
            if keep && position < self.index {
                before += 1;
            }
            position += 1;
            keep
        });
        self.index = before.min(self.entries.len().saturating_sub(1));
        if self.entry.as_ref().is_some_and(|e| paths.contains(&e.path)) {
            self.doc = None;
            self.config.selected = None;
            self.load_entry(self.index);
        }
    }

    /// Delete the current file permanently.
    pub fn delete_current(&mut self) {
        let Some(entry) = self.entry.clone() else {
            return;
        };
        if entry.in_archive() {
            self.note("压缩包内的图片不能删除", true);
            return;
        }
        match std::fs::remove_file(&entry.path) {
            Ok(()) => {
                self.removed(&HashSet::from([entry.path.clone()]));
                self.note(format!("已永久删除 {}", entry.path.display()), false);
            }
            Err(error) => self.note(format!("无法删除：{error}"), true),
        }
    }

    /// Delete every marked file permanently.
    pub fn delete_marked(&mut self) {
        let mut removed = HashSet::new();
        let mut errors = Vec::new();
        for path in self.marks.paths() {
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    removed.insert(path);
                }
                Err(error) => errors.push(format!("{}: {error}", path.display())),
            }
        }
        self.removed(&removed);
        if errors.is_empty() {
            self.note(format!("已删除 {} 个标记文件", removed.len()), false);
        } else {
            self.note(errors.join("；"), true);
        }
    }

    pub fn toggle_mark(&mut self) {
        let Some(entry) = self.entry.as_ref() else {
            return;
        };
        if entry.in_archive() {
            self.note("压缩包内的图片不能标记删除", true);
            return;
        }
        let path = entry.path.clone();
        self.marks.toggle(&path);
    }

    /// Whether the current file is marked for deletion.
    pub fn current_marked(&self) -> bool {
        self.entry
            .as_ref()
            .is_some_and(|entry| self.marks.contains(&entry.path))
    }

    // ---- gallery tool ----

    /// List `directory` (or the folder of the current image, the remembered
    /// one, Pictures or home) and show the gallery.
    pub fn open_gallery(&mut self, directory: Option<PathBuf>) {
        let directory = directory
            .or_else(|| {
                self.entry.as_ref().and_then(|entry| {
                    codec::host_file(&entry.path)
                        .parent()
                        .map(Path::to_path_buf)
                })
            })
            .or_else(|| self.gallery.directory.clone());
        let saved = self.config.gallery_dir.clone();
        if let Err(error) = self.gallery.open(directory.as_deref(), saved) {
            self.note(error, true);
            return;
        }
        self.config.gallery_dir.clone_from(&self.gallery.directory);
        if self.mode == Mode::Gallery {
            self.trigger();
        } else {
            self.enter(Mode::Gallery);
        }
    }

    pub fn gallery_up(&mut self) {
        if let Some(parent) = self.gallery.parent() {
            self.open_gallery(Some(parent));
        }
    }

    pub fn gallery_toggle_hidden(&mut self) {
        self.gallery.show_hidden = !self.gallery.show_hidden;
        let directory = self.gallery.directory.clone();
        self.open_gallery(directory);
    }

    pub fn gallery_open_folder(&mut self, index: usize) {
        let path = self
            .gallery
            .listing
            .as_ref()
            .and_then(|listing| listing.folders.get(index))
            .map(|item| item.path.clone());
        if let Some(path) = path {
            self.open_gallery(Some(path));
        }
    }

    /// Open a gallery image and return to the normal mode.
    pub fn gallery_open_image(&mut self, index: usize) {
        let path = self
            .gallery
            .listing
            .as_ref()
            .and_then(|listing| listing.images.get(index))
            .map(|item| item.path.clone());
        if let Some(path) = path {
            let directory = self.gallery.directory.clone();
            self.open_path(&path);
            self.gallery.directory = directory;
            self.leave(Leave::Ask);
        }
    }

    // ---- quick sort tool ----

    /// Move the current file into sort slot `slot`, asking for the folder the
    /// first time.
    pub fn sort_into(&mut self, slot: usize) {
        if self.sort.folders[slot].is_none() {
            self.choose_sort_folder(slot);
            return;
        }
        let Some(entry) = self.entry.clone() else {
            return;
        };
        if entry.in_archive() {
            self.note("压缩包内的图片不能移动", true);
            return;
        }
        match self.sort.move_into(slot, &entry.path) {
            Ok(destination) => {
                self.removed(&HashSet::from([entry.path.clone()]));
                self.note(format!("已移动到 {}", destination.display()), false);
            }
            Err(error) => self.note(error, true),
        }
    }

    pub fn sort_undo(&mut self) {
        match self.sort.undo() {
            Ok(original) => {
                self.note("已撤销移动", false);
                self.open_path(&original);
            }
            Err(error) => self.note(error, true),
        }
    }

    pub fn choose_sort_folder(&mut self, slot: usize) {
        if let Some(folder) = self.host.pick_folder("选择快速分类文件夹") {
            self.sort.folders[slot] = Some(folder);
            self.save_session();
        }
    }

    // ---- settings persistence ----

    pub(super) fn remember_options(&mut self) {
        let Some(entry) = &self.entry else { return };
        if let Some(file) = self
            .config
            .files
            .iter_mut()
            .find(|file| file.path == entry.path)
        {
            file.options.clone_from(&self.options);
        } else if self.options != config::default_options() {
            self.config.files.push(config::File {
                path: entry.path.clone(),
                options: self.options.clone(),
                items: selection_item(entry).map(Some).into_iter().collect(),
            });
        }
    }

    pub fn save_session(&mut self) {
        self.remember_options();
        let Some(path) = &self.config_path else {
            return;
        };
        if let Some(entry) = &self.entry {
            self.config.selected = Some(config::Selection {
                path: entry.path.clone(),
                item: selection_item(entry),
            });
        }
        self.config.export.clone_from(&self.export);
        self.config.quick_folders = self.sort.folders.to_vec();
        if let Some(directory) = self.gallery.directory.clone() {
            self.config.gallery_dir = Some(directory);
        }
        if let Err(error) = config::save(path, &self.config) {
            self.note(format!("无法保存配置：{error}"), true);
        }
    }

    pub fn clear_info(&mut self) {
        self.cancel(Kind::Metadata);
        self.info = None;
    }

    pub fn loading_info(&self) -> bool {
        self.engine.busy(Kind::Metadata)
    }

    /// Refresh from disk each time the panel opens.
    pub fn load_info(&mut self) {
        self.clear_info();
        if let Some(entry) = &self.entry {
            self.engine.submit(Job::Metadata(entry.path.clone()));
        }
    }
}
