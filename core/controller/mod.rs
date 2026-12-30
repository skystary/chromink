//! The application controller: everything the front end shows and every
//! decision it does not make. It owns the mode, the paging sequence, the open
//! document, per-file states, deletion marks, tools, settings and background
//! work. The front end sends it commands, asks it for the [`Layout`] and the
//! current [`Frame`], and draws.
//!
//! Interactions only the platform can provide (dialogs, printing, the window
//! title) go through the [`Host`] the front end supplies.
mod modes;
mod navigate;
mod params;
mod save;

pub use modes::Leave;

use crate::{
    codec,
    config::{self, Config, ExportSettings},
    document::{Adjust, Document},
    engine::{Engine, Kind, Output, Waker},
    file_state::FileStates,
    layout::{self, Layout},
    library::Entry,
    marks::Marks,
    mode::Mode,
    pipeline::Frame,
    tools::{gallery::Gallery, sort::Sort, CorrectionDraft},
    TraceOptions,
};
use image::RgbaImage;
use std::path::{Path, PathBuf};

/// Answer to the unsaved-changes question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Save,
    Discard,
    Cancel,
}

/// Platform services the controller needs from the front end.
pub trait Host {
    /// Ask whether to save the unsaved changes of `count` files.
    fn confirm_unsaved(&mut self, count: usize) -> Answer;
    /// Ask where to save; `None` when cancelled.
    fn save_path(
        &mut self,
        title: &str,
        directory: &Path,
        name: &str,
        extension: &str,
    ) -> Option<PathBuf>;
    /// Ask for a folder; `None` when cancelled.
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf>;
    /// Show the print dialog for `image`. `Ok(false)` when cancelled.
    fn print(&mut self, image: &RgbaImage) -> Result<bool, String>;
    fn set_title(&mut self, title: &str);
    /// Play a Live Photo's movie over the image, once and muted, filling
    /// the canvas like the photo (`fill`) or fitting inside it. Platforms
    /// without a system player report an error.
    fn play_live(&mut self, _movie: &Path, _fill: bool) -> Result<(), String> {
        Err("此平台暂不支持播放实况照片".into())
    }
}

/// A status message for the front end.
#[derive(Clone, Debug)]
pub struct Note {
    pub text: String,
    pub error: bool,
}

/// What closing the application needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quit {
    /// The user cancelled saving; stay open.
    Cancel,
    /// Files are marked for deletion; ask what to do with them.
    Marked,
    /// Ready to quit.
    Ready,
}

pub struct Controller {
    mode: Mode,
    pub files: FileStates,
    pub marks: Marks,
    engine: Engine,
    waker: Waker,
    host: Box<dyn Host>,

    config: Config,
    config_path: Option<PathBuf>,
    pub export: ExportSettings,
    pub options: TraceOptions,
    /// Quick adjustments carried from image to image.
    pub adjust: Adjust,

    pub entries: Vec<Entry>,
    pub index: usize,
    pub entry: Option<Entry>,
    /// The open image; `None` while decoding or when it failed.
    pub doc: Option<Document>,
    frame: Option<Frame>,
    frame_version: u64,
    actual_size: bool,

    pub gallery: Gallery,
    pub sort: Sort,
    pub info: Option<(PathBuf, codec::Info)>,
    notes: Vec<Note>,
    /// A save whose result opens when it finishes (correction).
    open_after_save: Option<u64>,
}

impl Controller {
    /// Create the controller. `waker` is called from worker threads when
    /// results are ready; the front end then calls [`Controller::poll`] on
    /// its own thread.
    pub fn new(waker: Waker, host: Box<dyn Host>) -> Self {
        Self::with_config_path(waker, host, config::path())
    }

    fn with_config_path(waker: Waker, host: Box<dyn Host>, config_path: PathBuf) -> Self {
        crate::control::memory_budget();
        let mut notes = Vec::new();
        let (config, config_path) = match config::load(&config_path) {
            Ok(config) => (config, Some(config_path)),
            Err(error) => {
                notes.push(Note {
                    text: format!("无法读取配置，本次不覆盖原文件：{error}"),
                    error: true,
                });
                (Config::default(), None)
            }
        };
        let mut sort = Sort::default();
        for (slot, folder) in sort.folders.iter_mut().zip(&config.quick_folders) {
            slot.clone_from(folder);
        }
        let export = config.export.clone();
        Self {
            mode: Mode::Normal,
            files: FileStates::default(),
            marks: Marks::default(),
            engine: Engine::new(waker.clone()),
            waker,
            host,
            config,
            config_path,
            export,
            options: TraceOptions::default(),
            adjust: Adjust::default(),
            entries: Vec::new(),
            index: 0,
            entry: None,
            doc: None,
            frame: None,
            frame_version: 0,
            actual_size: false,
            gallery: Gallery::default(),
            sort,
            info: None,
            notes,
            open_after_save: None,
        }
    }

    /// Open what the application starts with: `startup`, else the last
    /// selected file, else the last gallery folder.
    pub fn start(&mut self, startup: Option<PathBuf>) {
        if let Some(path) = startup {
            self.open_path(&path);
        } else if let Some(selected) = self
            .config
            .selected
            .clone()
            .filter(|s| codec::host_file(&s.path).is_file())
        {
            self.open_selected(&selected.path, selected.item);
        } else if let Some(directory) = self.config.gallery_dir.clone() {
            self.open_gallery(Some(directory));
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// What the window shows in the current mode.
    pub fn layout(&self) -> Layout {
        layout::layout(self.mode, self.doc.is_some() || self.frame.is_some())
    }

    /// The latest preview frame and its version (changes with every frame).
    pub fn frame(&self) -> (Option<&Frame>, u64) {
        (self.frame.as_ref(), self.frame_version)
    }

    /// Whether changes are tracked as unsaved in the current mode.
    pub fn tracked(&self) -> bool {
        self.mode.tracks_changes()
    }

    /// Status messages since the last call.
    pub fn take_notes(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.notes)
    }

    pub(crate) fn note(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if !text.is_empty() {
            self.notes.push(Note { text, error });
        }
    }

    /// The movie of the open Live Photo, when it has one.
    pub fn live_video(&self) -> Option<&Path> {
        self.doc.as_ref()?.entry.live.as_deref()
    }

    /// Play the open Live Photo's movie.
    pub fn play_live(&mut self) {
        let Some(movie) = self.live_video().map(Path::to_path_buf) else {
            return;
        };
        let fill = self.layout().fit == layout::Fit::Cover;
        if let Err(error) = self.host.play_live(&movie, fill) {
            self.note(error, true);
        }
    }

    pub fn correction(&self) -> Option<&CorrectionDraft> {
        self.doc.as_ref()?.tools()?.correction.as_ref()
    }

    pub fn correction_mut(&mut self) -> Option<&mut CorrectionDraft> {
        self.doc.as_mut()?.tools_mut().correction.as_mut()
    }

    /// Stored pixel size of the open image.
    pub fn source_size(&self) -> (f64, f64) {
        self.doc.as_ref().map_or((1.0, 1.0), |doc| {
            let source = doc.source();
            (f64::from(source.width()), f64::from(source.height()))
        })
    }

    pub fn set_actual_size(&mut self, active: bool) {
        self.actual_size = active;
        if !(active && self.want_detail()) && self.doc.is_some() {
            self.refresh();
        }
    }

    /// Ask for a new preview frame of the current mode; it arrives through
    /// [`Controller::poll`].
    pub fn refresh(&mut self) {
        let Some(doc) = self.doc.as_mut() else {
            self.frame = None;
            self.frame_version += 1;
            return;
        };
        doc.adjust = self.adjust;
        let mut snapshot = Box::new(doc.clone());
        if self.actual_size && self.mode.shows_upright() {
            snapshot.use_full_source();
        }
        self.engine
            .submit(crate::engine::Job::Preview(snapshot, self.mode));
    }

    /// Take finished background work. Call when the waker fires. Returns
    /// whether anything visible changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = self.gallery.poll();
        let outputs = self.engine.take_ready();
        changed |= !outputs.is_empty();
        for output in outputs {
            let current = self.entry.as_ref().map(Entry::key);
            match output {
                Output::Metadata(path, info)
                    if self.entry.as_ref().is_some_and(|e| e.path == path) =>
                {
                    self.info = Some((path, info));
                }
                Output::Decoded(key, result) if Some(&key) == current.as_ref() => match result {
                    Ok(pixels) => self.opened(pixels),
                    Err(error) => {
                        self.frame = None;
                        self.frame_version += 1;
                        self.note(format!("无法解码：{error}"), true);
                    }
                },
                Output::Preview(key, result) if Some(&key) == current.as_ref() => match result {
                    Ok(frame) => {
                        self.frame = Some(frame);
                        self.frame_version += 1;
                    }
                    Err(error) => self.note(error, true),
                },
                Output::Traced(key, result) if Some(&key) == current.as_ref() => match result {
                    Ok(trace) => {
                        if let Some(doc) = self.doc.as_mut() {
                            crate::tools::trace::keep(doc, trace);
                        }
                        self.refresh();
                        self.note("描摹完成", false);
                    }
                    Err(error) => self.note(format!("描摹失败：{error}"), true),
                },
                Output::Exported(id, key, saved, result) => self.exported(id, key, *saved, result),
                Output::Printable(result) => {
                    match result.and_then(|image| self.host.print(&image)) {
                        Ok(true) => self.note("已发送到打印机", false),
                        Ok(false) => self.note("已取消打印", false),
                        Err(error) => self.note(format!("打印失败：{error}"), true),
                    }
                }
                _ => {}
            }
        }
        changed
    }

    pub(crate) fn cancel(&mut self, kind: Kind) {
        self.engine.cancel(kind);
    }

    /// Title line: trace settings in the trace mode, otherwise position, size
    /// and file size.
    pub fn title_info(&self) -> String {
        if self.mode.has(crate::tools::Tool::Trace) {
            let options = &self.options;
            let trim = crate::params::trim_number;
            let mut parts = vec![
                format!("色数 {}", options.colors),
                match options.quantization.as_str() {
                    "vc" => "VC 减色".into(),
                    "wl" => "WL 减色".into(),
                    _ => "MC 减色".into(),
                },
                match options.tracing.as_str() {
                    "vecline" => "Vecline 描摹".into(),
                    _ => "Potrace".into(),
                },
                format!("精度 {}", trim(options.prescale)),
            ];
            if options.tracing == "vecline" {
                parts.push(format!("精修 {}", options.vecline_iterations));
            } else {
                parts.push(format!("斑点 {}", options.despeckle));
                parts.push(format!("转角 {}", trim(options.smooth_corners)));
                parts.push(format!("优化 {}", trim(options.optimize_paths)));
            }
            return parts.join(" · ");
        }
        let Some(entry) = &self.entry else {
            return "图库".into();
        };
        format!(
            "{} / {} · {} × {} · {}",
            self.index + 1,
            self.entries.len().max(1),
            entry.width,
            entry.height,
            format_bytes(entry.bytes)
        )
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1_048_576 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / 1_048_576.0)
    }
}

#[cfg(test)]
mod tests;
