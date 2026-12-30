//! Tools: what each application mode works with. A mode lists its tools
//! (`mode::Mode::tools`); entering a mode starts them through [`start`], and
//! Esc clears their selection through [`clear_selection`]. Image tools keep
//! per-file settings in [`ToolSettings`]; the gallery and quick sort are
//! application tools with their own state in the controller.
pub mod correction;
pub mod crop;
pub mod filter;
pub mod gallery;
pub mod sort;
pub mod trace;

pub use correction::CorrectionDraft;
pub use filter::FILTER_IDS;
pub use trace::Trace;

use crate::{document::Document, engine::Job, TraceOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Trace,
    Crop,
    Correction,
    Filter,
    Gallery,
    Sort,
}

/// Static properties of a tool.
pub struct ToolInfo {
    pub tool: Tool,
    pub name: &'static str,
    /// Works on an open image.
    pub needs_image: bool,
    /// Changes it makes are unsaved until saved; leaving asks.
    pub tracks_changes: bool,
    /// Works on stored pixels, so the image is shown without orientation
    /// correction.
    pub stored_pixels: bool,
}

pub const TOOLS: [ToolInfo; 6] = [
    ToolInfo {
        tool: Tool::Trace,
        name: "描摹",
        needs_image: true,
        tracks_changes: true,
        stored_pixels: true,
    },
    ToolInfo {
        tool: Tool::Crop,
        name: "裁剪",
        needs_image: true,
        tracks_changes: true,
        stored_pixels: true,
    },
    ToolInfo {
        tool: Tool::Correction,
        name: "透视校正",
        needs_image: true,
        tracks_changes: true,
        stored_pixels: true,
    },
    ToolInfo {
        tool: Tool::Filter,
        name: "滤镜",
        needs_image: true,
        tracks_changes: true,
        stored_pixels: true,
    },
    ToolInfo {
        tool: Tool::Gallery,
        name: "图库",
        needs_image: false,
        tracks_changes: false,
        stored_pixels: false,
    },
    ToolInfo {
        tool: Tool::Sort,
        name: "快速分类",
        needs_image: true,
        tracks_changes: false,
        stored_pixels: false,
    },
];

impl Tool {
    pub fn info(self) -> &'static ToolInfo {
        TOOLS
            .iter()
            .find(|info| info.tool == self)
            .expect("every tool is registered")
    }

    /// Works on the open image's pixels (has per-file settings).
    pub fn is_image_tool(self) -> bool {
        self.info().stored_pixels
    }
}

/// Per-file settings of the image tools, allocated while a mode with image
/// tools is active and dropped otherwise.
#[derive(Clone, Default)]
pub struct ToolSettings {
    pub filters: [f64; 6],
    pub correction: Option<CorrectionDraft>,
    pub trace: Option<Trace>,
    pub crop: crop::Selection,
}

impl ToolSettings {
    pub(crate) fn is_empty(&self) -> bool {
        self.filters.iter().all(|value| *value == 0.0) && self.correction.is_none()
    }
}

/// What an image tool asks for when it starts: on entering its mode, when
/// another image opens in the mode, or when its parameters change.
pub enum Start {
    /// Nothing up front.
    Idle,
    /// Done on the spot; the text is for the status line.
    Done(String),
    /// Work for the background engine.
    Job(Job),
}

/// Start image `tool` on `document`. Application tools (gallery, sort) are
/// started by the controller, which owns their state.
pub fn start(document: &mut Document, tool: Tool, options: &TraceOptions) -> Start {
    match tool {
        Tool::Trace => Start::Job(trace::start(document, options)),
        Tool::Crop => {
            crop::start(document);
            Start::Idle
        }
        Tool::Correction => correction::start(document).map_or(Start::Idle, Start::Done),
        Tool::Filter | Tool::Gallery | Tool::Sort => Start::Idle,
    }
}

/// Whether `tool` has a selection on `document`. Trace and filter have none
/// yet; the interface is the same for every tool.
pub fn has_selection(document: &Document, tool: Tool) -> bool {
    match tool {
        Tool::Crop => crop::has_selection(document),
        Tool::Correction => correction::has_selection(document),
        Tool::Trace | Tool::Filter | Tool::Gallery | Tool::Sort => false,
    }
}

/// Clear `tool`'s selection. Returns whether there was one.
pub fn clear_selection(document: &mut Document, tool: Tool, tracked: bool) -> bool {
    if !has_selection(document, tool) {
        return false;
    }
    match tool {
        Tool::Crop => crop::clear_selection(document),
        Tool::Correction => {
            correction::clear_selection(document);
            touch(document, tracked);
        }
        _ => {}
    }
    true
}

/// Whether `tool` currently contributes anything to the image.
pub fn active(document: &Document, tool: Tool) -> bool {
    let Some(settings) = document.tools() else {
        return false;
    };
    match tool {
        Tool::Filter => settings.filters.iter().any(|value| *value > 0.0),
        Tool::Correction => settings
            .correction
            .as_ref()
            .is_some_and(|draft| draft.perspective),
        Tool::Trace => settings.trace.is_some(),
        Tool::Crop | Tool::Gallery | Tool::Sort => false,
    }
}

/// Record a change to tool settings (filters, correction corners).
pub fn touch(document: &mut Document, tracked: bool) {
    document.tools_mut();
    document.file.changed(tracked);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library, mode::Mode};

    #[test]
    fn start_triggers_each_tool_and_correction_quad_is_a_selection() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("a.png");
        image::RgbaImage::from_pixel(40, 40, image::Rgba([200, 200, 200, 255]))
            .save(&path)
            .unwrap();
        let entry = library::import_path(&path).unwrap().remove(0);
        let mut document = Document::open(entry, Default::default()).unwrap();
        let options = TraceOptions::default();
        assert!(matches!(
            start(&mut document, Tool::Trace, &options),
            Start::Job(_)
        ));
        assert!(matches!(
            start(&mut document, Tool::Filter, &options),
            Start::Idle
        ));

        document.set_mode(Mode::Correction);
        assert!(matches!(
            start(&mut document, Tool::Correction, &options),
            Start::Done(_)
        ));
        // Started once per file: a second start keeps the user's corners.
        assert!(matches!(
            start(&mut document, Tool::Correction, &options),
            Start::Idle
        ));
        document.tools_mut().correction.as_mut().unwrap().corners[0] = [5.0, 5.0];
        assert!(has_selection(&document, Tool::Correction));
        assert!(clear_selection(&mut document, Tool::Correction, true));
        assert!(!has_selection(&document, Tool::Correction));
        assert!(!clear_selection(&mut document, Tool::Correction, true));
        assert!(document.is_dirty());
    }
}
