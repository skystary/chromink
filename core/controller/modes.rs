//! The one way into and out of every mode. Entering re-renders and ends with
//! [`Controller::trigger`], which starts the mode's tools; what a tool does
//! on start, how its selection clears and how it stops are the tool's own
//! business (`tools`).
use super::Controller;
use crate::{
    engine::Kind,
    mode::Mode,
    tools::{self, Start, Tool},
};

/// How a mode is left.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    /// Ask about unsaved changes; cancelling keeps the mode.
    Ask,
    /// Drop unsaved changes without asking (Esc).
    Discard,
}

impl Controller {
    /// Enter `mode`. Modes do not nest: a different mode is left first
    /// (asking about unsaved changes). Returns `false` when the mode cannot
    /// be entered or the user cancelled.
    pub fn enter(&mut self, mode: Mode) -> bool {
        if mode == self.mode {
            return true;
        }
        if mode.is_normal() {
            return self.leave(Leave::Ask);
        }
        if mode.needs_image() && self.doc.is_none() {
            return false;
        }
        if !self.mode.is_normal() && !self.leave(Leave::Ask) {
            return false;
        }
        self.mode = mode;
        if let Some(doc) = self.doc.as_mut() {
            doc.set_mode(mode);
        }
        self.refresh();
        self.trigger();
        true
    }

    /// Leave the current mode for [`Mode::Normal`].
    pub fn leave(&mut self, how: Leave) -> bool {
        let mode = self.mode;
        if mode.is_normal() {
            return true;
        }
        if mode.tracks_changes() {
            match how {
                Leave::Ask => {
                    if !self.confirm_unsaved() {
                        return false;
                    }
                }
                Leave::Discard => self.discard_unsaved(),
            }
        }
        for tool in mode.tools() {
            self.stop(*tool);
        }
        self.mode = Mode::Normal;
        if let Some(doc) = self.doc.as_mut() {
            doc.set_mode(Mode::Normal);
        }
        self.files.release_tools();
        self.refresh();
        true
    }

    /// A mode's shortcut: enter it, or leave it (asking) when active.
    pub fn toggle(&mut self, mode: Mode) {
        if self.mode == mode {
            self.leave(Leave::Ask);
        } else if mode == Mode::Gallery {
            self.open_gallery(None);
        } else {
            self.enter(mode);
        }
    }

    /// Esc: clear the current tools' selection if there is one, otherwise
    /// leave without saving. Returns `false` in the normal mode.
    pub fn escape(&mut self) -> bool {
        if self.clear_selection() {
            return true;
        }
        if self.mode.is_normal() {
            return false;
        }
        self.leave(Leave::Discard);
        true
    }

    /// Start every tool of the current mode. The single trigger for tool
    /// work: entering a mode, opening another image in it and changing a
    /// tool's parameters all come through here.
    pub fn trigger(&mut self) {
        if self.mode.uses_image_tools() && self.want_detail() {
            return;
        }
        for tool in self.mode.tools() {
            match tool {
                Tool::Gallery => {
                    if self.gallery.listing.is_none() {
                        let directory = self.gallery.directory.clone();
                        if let Err(error) = self.gallery.open(directory.as_deref(), None) {
                            self.note(error, true);
                        }
                    }
                    self.gallery.start(&self.waker);
                }
                Tool::Sort => {}
                tool => {
                    let options = self.options.clone();
                    let Some(doc) = self.doc.as_mut() else {
                        continue;
                    };
                    match tools::start(doc, *tool, &options) {
                        Start::Idle => {}
                        Start::Done(message) => {
                            self.note(message, false);
                            self.refresh();
                        }
                        Start::Job(job) => {
                            self.engine.submit(job);
                            self.note("处理中…", false);
                        }
                    }
                }
            }
        }
    }

    /// Stop `tool`'s background work when its mode is left.
    fn stop(&mut self, tool: Tool) {
        match tool {
            Tool::Gallery => self.gallery.stop(),
            Tool::Trace => self.cancel(Kind::Trace),
            _ => {}
        }
    }

    /// Whether any tool of the current mode has a selection.
    pub fn has_selection(&self) -> bool {
        let Some(doc) = self.doc.as_ref() else {
            return false;
        };
        self.mode
            .tools()
            .iter()
            .any(|tool| tools::has_selection(doc, *tool))
    }

    /// Clear the selection of the current mode's tools. Returns whether
    /// there was one.
    fn clear_selection(&mut self) -> bool {
        let tracked = self.tracked();
        let Some(doc) = self.doc.as_mut() else {
            return false;
        };
        let mut cleared = false;
        for tool in self.mode.tools() {
            cleared |= tools::clear_selection(doc, *tool, tracked);
        }
        if cleared {
            self.refresh();
        }
        cleared
    }

    /// Y: in the crop mode, crop the selection, or leave without one;
    /// elsewhere enter the crop mode.
    pub fn crop_key(&mut self) {
        let selected = self
            .doc
            .as_ref()
            .is_some_and(|doc| tools::crop::selection(doc).is_some());
        if self.mode.has(Tool::Crop) && selected {
            self.apply_crop();
        } else {
            self.toggle(Mode::Crop);
        }
    }

    /// Crop to the selection; stays in the crop mode.
    pub fn apply_crop(&mut self) {
        let frame = self.frame.as_ref().map_or((1, 1), |frame| frame.base_size);
        let tracked = self.tracked();
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        match tools::crop::apply(doc, frame, tracked) {
            Ok(()) => {
                self.note("已裁剪", false);
                self.refresh();
            }
            Err(error) => self.note(error, true),
        }
    }

    /// The crop rubber band, `[x, y, w, h]` in preview-frame pixels.
    pub fn crop_selection(&self) -> Option<[f64; 4]> {
        self.doc.as_ref().and_then(tools::crop::selection)
    }

    pub fn set_crop_selection(&mut self, rect: Option<[f64; 4]>) {
        if let Some(doc) = self.doc.as_mut() {
            tools::crop::select(doc, rect);
        }
    }
}

impl Controller {
    /// Move correction corner `index` to `point` (stored pixels).
    pub fn move_corner(&mut self, index: usize, point: [f64; 2], begin: bool) {
        let tracked = self.tracked();
        if let Some(doc) = self.doc.as_mut() {
            tools::correction::move_corner(doc, index, point, begin, tracked);
            self.refresh();
        }
    }
}
