//! Crop: a rubber-band selection in preview-frame coordinates, applied to
//! the file's recipe.
use crate::{document::Document, ops::EditOp};

/// The crop selection, `[x, y, width, height]` in preview-frame pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Selection {
    pub rect: Option<[f64; 4]>,
}

/// A fresh crop starts without a selection.
pub(super) fn start(document: &mut Document) {
    document.tools_mut().crop = Selection::default();
}

pub(super) fn has_selection(document: &Document) -> bool {
    document
        .tools()
        .is_some_and(|settings| settings.crop.rect.is_some())
}

pub(super) fn clear_selection(document: &mut Document) {
    document.tools_mut().crop.rect = None;
}

/// Replace the selection (the front end drives the rubber band).
pub fn select(document: &mut Document, rect: Option<[f64; 4]>) {
    document.tools_mut().crop.rect = rect;
}

pub fn selection(document: &Document) -> Option<[f64; 4]> {
    document.tools().and_then(|settings| settings.crop.rect)
}

/// Crop to the selection, given in a preview frame of `frame` size, then
/// clear it so the next crop starts fresh.
pub fn apply(document: &mut Document, frame: (u32, u32), tracked: bool) -> Result<(), String> {
    let rect = selection(document).ok_or("请先框选裁剪区域")?;
    crop(document, rect, frame, tracked)?;
    clear_selection(document);
    Ok(())
}

/// Crop to `rect` (x, y, w, h) given in coordinates of a preview frame of
/// `frame` size. The view rotation is folded into the recipe first, so the
/// rectangle matches what was shown.
fn crop(
    document: &mut Document,
    rect: [f64; 4],
    frame: (u32, u32),
    tracked: bool,
) -> Result<(), String> {
    let [x, y, w, h] = rect;
    if w < 2.0 || h < 2.0 {
        return Err("裁剪区域太小".into());
    }
    let mut recipe = document.recipe().clone();
    if document.file.rotation != 0 {
        recipe.steps.push(EditOp::Rotate {
            degrees: document.file.rotation,
        });
        document.file.rotation = 0;
    }
    let (full_w, full_h) = crate::document::recipe_dimensions(document.source(), &recipe);
    let sx = full_w.max(1.0) / f64::from(frame.0.max(1));
    let sy = full_h.max(1.0) / f64::from(frame.1.max(1));
    recipe.steps.push(EditOp::Crop {
        x: x * sx,
        y: y * sy,
        width: w * sx,
        height: h * sy,
    });
    document.commit(recipe, tracked);
    Ok(())
}
