//! Saving and printing: background exports, the unsaved-changes question,
//! SVG and correction saves, and quitting.
use super::{Answer, Controller, Quit};
use crate::{
    codec, config,
    document::{Document, Pixels},
    engine::Job,
    export,
    file_state::{FileState, Key},
    library,
    tools::Tool,
};
use std::path::PathBuf;

impl Controller {
    fn export_settings(&self) -> export::Settings {
        export::Settings {
            format: self.export.format.clone(),
            quality: self.export.quality,
            scale: self.export.scale,
            filter: self.export.filter.clone(),
            suffix: config::sanitize_suffix(&self.export.suffix),
        }
    }

    /// Where to save: the planned default, or a path from the save dialog.
    /// `None` when the dialog was cancelled.
    fn export_target(&mut self, save_as: bool) -> Result<Option<export::Target>, String> {
        let doc = self.doc.as_ref().ok_or("请先打开图片")?;
        if !save_as {
            return Ok(Some(export::Target::Planned));
        }
        let plan = export::plan(doc, self.mode, &self.export_settings())?;
        let directory = plan
            .directory
            .filter(|path| path.is_dir())
            .or_else(chromink_platform::download_dir)
            .ok_or("无法定位保存文件夹")?;
        let title = format!("另存为 {} 图片", plan.extension.to_uppercase());
        Ok(self
            .host
            .save_path(&title, &directory, &plan.file_name, plan.extension)
            .map(export::Target::Path))
    }

    /// Save the open image in the background.
    pub fn save_image(&mut self, save_as: bool) {
        let target = match self.export_target(save_as) {
            Ok(Some(target)) => target,
            Ok(None) => return,
            Err(error) => {
                self.note(error, true);
                return;
            }
        };
        let Some(doc) = self.doc.as_ref() else {
            return;
        };
        let job = Job::Export(
            Box::new(doc.clone()),
            self.mode,
            Box::new(self.export_settings()),
            target,
        );
        self.engine.submit(job);
        self.note("正在保存…", false);
    }

    /// Save the open image now. Used when the answer is needed before
    /// continuing (confirming before leaving or quitting).
    fn save_now(&mut self) -> Result<PathBuf, String> {
        let settings = self.export_settings();
        let mode = self.mode;
        let doc = self.doc.as_mut().ok_or("请先打开图片")?;
        let path = export::export(doc, mode, &settings, &export::Target::Planned)?;
        doc.mark_saved();
        Ok(path)
    }

    /// A background save finished. The file is clean only if it did not
    /// change after the save was requested.
    pub(super) fn exported(
        &mut self,
        id: u64,
        key: Key,
        saved: FileState,
        result: Result<PathBuf, String>,
    ) {
        let open_result = self.open_after_save == Some(id);
        if open_result {
            self.open_after_save = None;
        }
        let path = match result {
            Ok(path) => path,
            Err(error) => {
                self.note(error, true);
                return;
            }
        };
        let same = |state: &FileState| {
            state.recipe == saved.recipe
                && state.rotation == saved.rotation
                && state
                    .tools
                    .as_ref()
                    .map(|tools| (&tools.filters, &tools.correction))
                    == saved
                        .tools
                        .as_ref()
                        .map(|tools| (&tools.filters, &tools.correction))
        };
        let mut open_correction = false;
        match self.doc.as_mut() {
            Some(doc) if doc.entry.key() == key => {
                if same(&doc.file) {
                    doc.mark_saved();
                    open_correction = open_result && self.mode.has(Tool::Correction);
                }
            }
            _ => {
                let mut state = self.files.take(&key);
                if same(&state) {
                    state.mark_saved();
                }
                self.files.put(key.clone(), state);
            }
        }
        self.note(format!("已保存 {}", path.display()), false);
        // A correction save opens its result in the normal mode.
        if open_correction && self.leave(super::Leave::Ask) {
            self.open_path(&path);
        }
    }

    /// Print what is shown; the dialog opens when rendering finishes.
    pub fn print(&mut self) {
        let Some(doc) = self.doc.as_ref() else {
            return;
        };
        self.engine
            .submit(Job::Print(Box::new(doc.clone()), self.mode));
        self.note("正在准备打印…", false);
    }

    /// Save the trace result as SVG: to Pictures/chromink, or where the user
    /// chooses.
    pub fn save_svg(&mut self, save_as: bool) {
        let Some(entry) = self.entry.clone() else {
            return;
        };
        let svg = self
            .doc
            .as_ref()
            .and_then(|doc| doc.tools())
            .and_then(|settings| settings.trace.as_ref())
            .map(|trace| trace.svg.clone());
        let Some(svg) = svg else {
            if self.mode.has(Tool::Trace) {
                self.trigger();
            }
            self.note("还没有描摹结果", true);
            return;
        };
        let name = {
            let name = export::output_name(&entry.path, &self.options);
            entry
                .page()
                .map(|(page, image)| format!("{name}_page{}_image{}", page + 1, image + 1))
                .or_else(|| {
                    entry
                        .frame()
                        .map(|frame| format!("{name}_frame{}", frame + 1))
                })
                .unwrap_or(name)
        };
        let result = if save_as {
            let Some(directory) = chromink_platform::download_dir() else {
                self.note("无法定位系统下载文件夹", true);
                return;
            };
            let Some(path) =
                self.host
                    .save_path("另存为 SVG", &directory, &format!("{name}.svg"), "svg")
            else {
                return;
            };
            crate::storage::write(
                &path,
                svg.as_bytes(),
                crate::storage::Existing::Replace,
                None,
            )
            .map(|_| path)
        } else {
            chromink_platform::picture_dir()
                .or_else(chromink_platform::download_dir)
                .map(|directory| directory.join("chromink"))
                .ok_or_else(|| "无法定位图片文件夹".to_string())
                .and_then(|directory| {
                    crate::storage::write_unique(&directory, &name, "svg", svg.as_bytes())
                })
        };
        match result {
            Ok(path) => self.note(format!("已保存 {}", path.display()), false),
            Err(error) => self.note(error, true),
        }
    }

    /// Save the corrected image beside the source as `{name}_cor` (in the
    /// source's format) in the background, then open it.
    pub fn save_correction(&mut self) {
        if self.correction().is_none() {
            return;
        }
        let Some(doc) = self.doc.as_ref() else {
            return;
        };
        let format = match doc.entry.item.format() {
            codec::Format::Jpeg => "jpeg",
            codec::Format::WebP => "webp",
            _ => "png",
        };
        let settings = export::Settings {
            format: format.into(),
            quality: 95,
            scale: 100.0,
            filter: self.export.filter.clone(),
            suffix: "_cor".into(),
        };
        let job = Job::Export(
            Box::new(doc.clone()),
            self.mode,
            Box::new(settings),
            export::Target::Fresh,
        );
        self.open_after_save = Some(self.engine.submit(job));
        self.note("正在保存…", false);
    }

    /// Number of files with unsaved changes.
    pub fn unsaved_count(&self) -> usize {
        usize::from(self.doc.as_ref().is_some_and(Document::is_dirty)) + self.files.dirty().len()
    }

    /// Ask about unsaved changes of every file. "Don't save" forgets every
    /// change of those files. Returns `false` when the user cancels.
    pub(super) fn confirm_unsaved(&mut self) -> bool {
        let count = self.unsaved_count();
        if count == 0 {
            return true;
        }
        match self.host.confirm_unsaved(count) {
            Answer::Save => self.save_all(),
            Answer::Discard => {
                self.discard_unsaved();
                true
            }
            Answer::Cancel => false,
        }
    }

    /// Forget every change of every file with unsaved changes.
    pub(super) fn discard_unsaved(&mut self) {
        let mode = self.mode;
        if let Some(doc) = self.doc.as_mut().filter(|doc| doc.is_dirty()) {
            doc.clear();
            doc.set_mode(mode);
        }
        self.files.clear_dirty();
    }

    /// Save every file with unsaved changes with the export settings. Stops
    /// at the first failure and returns `false`.
    fn save_all(&mut self) -> bool {
        if self.doc.as_ref().is_some_and(Document::is_dirty) {
            if let Err(error) = self.save_now() {
                self.note(error, true);
                return false;
            }
        }
        for key in self.files.dirty() {
            let entry = self
                .entries
                .iter()
                .find(|entry| entry.key() == key)
                .cloned()
                .or_else(|| {
                    library::import_path(&key.0)
                        .ok()?
                        .into_iter()
                        .find(|entry| entry.key() == key)
                });
            let Some(entry) = entry else {
                self.note(format!("找不到 {}，未保存", key.0.display()), true);
                return false;
            };
            let pixels = match Pixels::decode(&entry, true) {
                Ok(pixels) => pixels,
                Err(error) => {
                    self.note(error, true);
                    return false;
                }
            };
            let mut doc = Document::from_pixels(entry.clone(), pixels, self.files.take(&key));
            doc.adjust = self.adjust;
            // Save through the same path as the open image.
            let current = (self.doc.replace(doc), self.entry.replace(entry));
            let result = self.save_now();
            let saved = std::mem::replace(&mut self.doc, current.0);
            self.entry = current.1;
            if let Some(saved) = saved {
                let (key, state) = saved.into_state();
                self.files.put(key.clone(), state);
            }
            if let Err(error) = result {
                self.note(error, true);
                return false;
            }
        }
        true
    }

    /// Closing the application: confirm unsaved changes, then report whether
    /// marked files still need a decision.
    pub fn quit(&mut self) -> Quit {
        if (self.mode.tracks_changes() || self.unsaved_count() > 0) && !self.confirm_unsaved() {
            return Quit::Cancel;
        }
        if !self.marks.is_empty() {
            return Quit::Marked;
        }
        self.save_session();
        Quit::Ready
    }

    /// Quit after deciding about marked files.
    pub fn finish_quit(&mut self, delete_marked: bool) {
        if delete_marked {
            self.delete_marked();
        }
        self.save_session();
    }
}
