//! The open image: its decoded pixels plus its [`FileState`].
use crate::{
    codec,
    control::WorkControl,
    file_state::{FileState, Key},
    library::Entry,
    mode::Mode,
    ops::{EditDocument, EditOp},
    tools::ToolSettings,
};
use image::RgbaImage;
use std::sync::Arc;

/// Longest side of the cached preview source.
pub const PREVIEW_SIDE: u32 = 1800;

/// Quick adjustments available in every mode; they affect preview, export
/// and print alike.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Adjust {
    pub auto_color: bool,
    pub grayscale: bool,
    pub blur: f64,
}

/// Decoded pixels of one image: full resolution and the preview-sized copy.
#[derive(Clone)]
pub struct Pixels {
    source: Arc<RgbaImage>,
    preview: Arc<RgbaImage>,
    hdr: Option<Arc<codec::HdrImage>>,
    /// Only the preview stored in the file; the full content is decoded on
    /// demand ([`Entry::preview_only`]).
    preview_only: bool,
}

impl Pixels {
    /// Decode `entry` (its full content when `detail`) and build the
    /// preview copy. Slow; runs on a worker.
    pub fn decode(entry: &Entry, detail: bool) -> Result<Self, String> {
        Self::decode_with(entry, detail, &WorkControl::unlimited())
    }

    pub(crate) fn decode_with(
        entry: &Entry,
        detail: bool,
        control: &WorkControl,
    ) -> Result<Self, String> {
        let detail = detail && entry.preview_only();
        let source = Arc::new(entry.decode(detail, control)?);
        control.check()?;
        let preview = resize_preview(&source);
        control.check()?;
        Ok(Self {
            preview,
            source,
            hdr: codec::hdr(&entry.path, &entry.item).map(Arc::new),
            preview_only: entry.preview_only() && !detail,
        })
    }
}

/// Cloning is cheap (pixels are shared); workers render from clones.
#[derive(Clone)]
pub struct Document {
    pub entry: Entry,
    source: Arc<RgbaImage>,
    preview: Arc<RgbaImage>,
    hdr: Option<Arc<codec::HdrImage>>,
    preview_only: bool,
    pub file: FileState,
    pub adjust: Adjust,
}

fn resize_preview(source: &Arc<RgbaImage>) -> Arc<RgbaImage> {
    let factor = (PREVIEW_SIDE as f64 / source.width() as f64)
        .min(PREVIEW_SIDE as f64 / source.height() as f64)
        .min(1.0);
    if factor >= 0.999 {
        return source.clone();
    }
    let width = (source.width() as f64 * factor).round().max(1.0) as u32;
    let height = (source.height() as f64 * factor).round().max(1.0) as u32;
    Arc::new(crate::scale::scale(
        source,
        width,
        height,
        crate::scale::Kernel::Area,
    ))
}

/// Size of `source` after `recipe`'s geometry steps.
pub(crate) fn recipe_dimensions(source: &RgbaImage, recipe: &EditDocument) -> (f64, f64) {
    let (mut width, mut height) = (source.width() as f64, source.height() as f64);
    for step in &recipe.steps {
        match step {
            EditOp::Crop {
                width: crop_w,
                height: crop_h,
                ..
            } => (width, height) = (*crop_w, *crop_h),
            EditOp::Rotate { degrees } if degrees % 180 != 0 => {
                std::mem::swap(&mut width, &mut height)
            }
            _ => {}
        }
    }
    (width, height)
}

impl Document {
    /// Decode `entry` and continue with its kept `file` state.
    pub fn open(entry: Entry, file: FileState) -> Result<Self, String> {
        let pixels = Pixels::decode(&entry, false)?;
        Ok(Self::from_pixels(entry, pixels, file))
    }

    /// Assemble a document from pixels decoded elsewhere.
    pub fn from_pixels(entry: Entry, pixels: Pixels, file: FileState) -> Self {
        Self {
            entry,
            source: pixels.source,
            preview: pixels.preview,
            hdr: pixels.hdr,
            preview_only: pixels.preview_only,
            file,
            adjust: Adjust::default(),
        }
    }

    /// Close the image, handing its state back for keeping.
    pub fn into_state(self) -> (Key, FileState) {
        (self.entry.key(), self.file)
    }

    pub fn recipe(&self) -> &EditDocument {
        &self.file.recipe
    }

    pub fn rotation(&self) -> u32 {
        self.file.rotation
    }

    pub fn tools(&self) -> Option<&ToolSettings> {
        self.file.tools.as_ref()
    }

    pub fn tools_mut(&mut self) -> &mut ToolSettings {
        self.file.tools.get_or_insert_with(ToolSettings::default)
    }

    pub fn source(&self) -> &Arc<RgbaImage> {
        &self.source
    }

    /// Whether only the preview stored in the file is loaded.
    pub fn is_preview_only(&self) -> bool {
        self.preview_only
    }

    /// This document with the full content loaded, for export and print.
    /// Slow; runs on a worker.
    pub fn detailed(self) -> Result<Self, String> {
        if !self.preview_only {
            return Ok(self);
        }
        let pixels = Pixels::decode(&self.entry, true)?;
        let adjust = self.adjust;
        let mut detailed = Self::from_pixels(self.entry, pixels, self.file);
        detailed.adjust = adjust;
        Ok(detailed)
    }

    /// The HDR rendition of the source (stored orientation), for display.
    pub fn hdr(&self) -> Option<&Arc<codec::HdrImage>> {
        self.hdr.as_ref()
    }

    pub(crate) fn use_full_source(&mut self) {
        self.preview = self.source.clone();
    }

    /// Stored pixels scaled to at most [`PREVIEW_SIDE`].
    pub fn preview_source(&self) -> &Arc<RgbaImage> {
        &self.preview
    }

    pub fn is_dirty(&self) -> bool {
        self.file.is_dirty()
    }

    pub fn mark_saved(&mut self) {
        self.file.mark_saved();
    }

    /// Forget every change of this file.
    pub fn clear(&mut self) {
        self.file = FileState::default();
    }

    /// Follow a mode change: tool modes get tool settings, others drop them.
    pub fn set_mode(&mut self, mode: Mode) {
        if mode.uses_image_tools() {
            self.tools_mut();
        } else {
            self.file.tools = None;
        }
    }

    pub(crate) fn commit(&mut self, recipe: EditDocument, tracked: bool) {
        if recipe == self.file.recipe {
            return;
        }
        self.file.changed(tracked);
        self.file.recipe = recipe;
        self.file.history.apply(self.file.recipe.clone());
    }

    pub fn can_undo(&self) -> bool {
        self.file.history.state().can_undo
    }

    pub fn undo(&mut self, tracked: bool) {
        self.file.changed(tracked);
        self.file.recipe = self.file.history.undo().document;
    }

    pub fn redo(&mut self, tracked: bool) {
        self.file.changed(tracked);
        self.file.recipe = self.file.history.redo().document;
    }

    /// Drop every operation.
    pub fn reset(&mut self, tracked: bool) {
        if self.file.recipe.steps.is_empty() {
            return;
        }
        let mut recipe = self.file.recipe.clone();
        recipe.steps.clear();
        self.commit(recipe, tracked);
    }

    /// Turn the view by `delta` degrees.
    pub fn rotate(&mut self, delta: u32, tracked: bool) {
        self.file.changed(tracked);
        self.file.rotation = (self.file.rotation + delta) % 360;
    }

    /// Size after the recipe's geometry steps, in stored-pixel units.
    pub fn dimensions(&self) -> (f64, f64) {
        recipe_dimensions(&self.source, &self.file.recipe)
    }
}
