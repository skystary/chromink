//! The one image pipeline. Preview frames, export and print all call it, so
//! what is saved is what was shown:
//!
//! stored pixels → recipe → adjustments → editor tool (filters, correction,
//! trace) → orientation and view rotation (viewer only).
use crate::{
    control::WorkControl,
    document::{Adjust, Document},
    library::workers,
    mode::Mode,
    ops::{adjust, correction, filters, pipeline as recipe, EditOp},
    tools::{Tool, FILTER_IDS},
};
use chromink_codec as codec;
use image::RgbaImage;
use std::sync::Arc;

/// Longest side of the corrected preview.
const CORRECTION_SIDE: u32 = 1600;

/// What the front end draws for the current document.
pub struct Frame {
    /// The processed image, ready to show.
    pub image: RgbaImage,
    /// Only a completed trace needs a separate image for the comparison pane.
    pub original: Option<RgbaImage>,
    /// `image` after the recipe and adjustments but before the tool and
    /// orientation: the coordinate space crop rectangles are given in.
    pub base_size: (u32, u32),
    /// The same picture in HDR, shown over `image` on displays that can.
    /// Only for an unprocessed view (normal mode, no edits or adjustments),
    /// so a processed preview is never covered by the plain source.
    pub hdr: Option<Arc<codec::HdrImage>>,
}

pub fn rotate(image: RgbaImage, degrees: u32) -> RgbaImage {
    match degrees % 360 {
        90 => image::imageops::rotate90(&image),
        180 => image::imageops::rotate180(&image),
        270 => image::imageops::rotate270(&image),
        _ => image,
    }
}

fn adjusted(document: &Document, image: RgbaImage) -> Result<RgbaImage, String> {
    let mut image = image;
    if document.adjust.auto_color {
        image = adjust::auto_color(&image);
    }
    if document.adjust.grayscale {
        image = adjust::grayscale(&image);
    }
    if document.adjust.blur > 0.0 {
        image = filters::apply_filter(&image, "blur", document.adjust.blur)?;
    }
    Ok(image)
}

fn with_filters(document: &Document, mut image: RgbaImage) -> Result<RgbaImage, String> {
    if let Some(workspace) = document.tools() {
        for (index, value) in workspace.filters.iter().enumerate() {
            if *value > 0.0 {
                image = filters::apply_filter(&image, FILTER_IDS[index], *value)?;
            }
        }
    }
    Ok(image)
}

/// Corners scaled from stored pixels to an image of `size`.
fn corrected(
    document: &Document,
    image: &RgbaImage,
    scale: (f64, f64),
) -> Result<Option<RgbaImage>, String> {
    let Some(draft) = document.tools().and_then(|w| w.correction.as_ref()) else {
        return Ok(None);
    };
    if !draft.perspective {
        return Ok(None);
    }
    let mut corners = draft.corners;
    for corner in &mut corners {
        corner[0] *= scale.0;
        corner[1] *= scale.1;
    }
    let quad = correction::validate_corners(&corners)?;
    correction::corrected_image(image, &quad, true, draft.dewarp).map(Some)
}

/// Orientation and view rotation the viewer applies on top of the pixels.
fn quarter(degrees: u32) -> codec::Orientation {
    use codec::Orientation::{NoTransforms, Rotate180, Rotate270, Rotate90};
    match degrees % 360 {
        90 => Rotate90,
        180 => Rotate180,
        270 => Rotate270,
        _ => NoTransforms,
    }
}

/// The recipe's crops and rotations applied to the HDR rendition, scaled
/// from source pixels to its size.
fn hdr_geometry(document: &Document, mut hdr: codec::HdrImage) -> Option<codec::HdrImage> {
    let factor = f64::from(hdr.width()) / f64::from(document.source().width().max(1));
    for step in &document.recipe().steps {
        hdr = match step {
            EditOp::Crop {
                x,
                y,
                width,
                height,
            } => hdr.cropped(x * factor, y * factor, width * factor, height * factor)?,
            EditOp::Rotate { degrees } => hdr.oriented(quarter(*degrees)),
            EditOp::Correction { .. } => return None,
        };
    }
    Some(hdr)
}

/// [`viewer_turn`] for the HDR rendition.
fn hdr_turn(document: &Document, hdr: codec::HdrImage) -> codec::HdrImage {
    use codec::Orientation::{NoTransforms, Rotate180, Rotate270, Rotate90};
    let turn = match document.rotation() % 360 {
        90 => Rotate90,
        180 => Rotate180,
        270 => Rotate270,
        _ => NoTransforms,
    };
    hdr.oriented(document.entry.item.orientation())
        .oriented(turn)
}

fn viewer_turn(document: &Document, image: RgbaImage) -> RgbaImage {
    let upright = codec::orient(image, document.entry.item.orientation());
    rotate(upright, document.rotation())
}

/// Render the preview for `mode`. Runs on the preview-sized source. Each
/// image tool of the mode adds its stage in a fixed order: filters, then
/// correction, then the trace result.
pub fn preview(document: &Document, mode: Mode, control: &WorkControl) -> Result<Frame, String> {
    let source = document.preview_source();
    // Crops are in source pixels; the preview copy is smaller.
    let factor = f64::from(source.width()) / f64::from(document.source().width().max(1));
    let base = recipe::render(
        source,
        &document.recipe().scaled(factor),
        workers(),
        control,
    )?;
    let base = adjusted(document, base)?;
    let base_size = base.dimensions();
    if mode.shows_upright() {
        let shown = viewer_turn(document, base);
        // HDR follows crops and rotations; anything that changes colour
        // shows the processed SDR picture only.
        let geometry = mode.is_normal()
            && document.recipe().geometry_only()
            && document.adjust == Adjust::default();
        let hdr = document.hdr().filter(|_| geometry).and_then(|hdr| {
            if document.recipe().steps.is_empty()
                && document.rotation() == 0
                && document.entry.item.orientation() == codec::Orientation::NoTransforms
            {
                return Some(Arc::clone(hdr));
            }
            hdr_geometry(document, hdr.as_ref().clone())
                .map(|image| Arc::new(hdr_turn(document, image)))
        });
        return Ok(Frame {
            image: shown,
            original: None,
            base_size,
            hdr,
        });
    }
    let mut image = base;
    if mode.has(Tool::Filter) {
        image = with_filters(document, image)?;
    }
    if mode.has(Tool::Correction) {
        let scale = (
            f64::from(base_size.0) / f64::from(document.source().width()),
            f64::from(base_size.1) / f64::from(document.source().height()),
        );
        if let Some(corrected) = corrected(document, &image, scale)? {
            image = fit(corrected, CORRECTION_SIDE);
        }
        return Ok(Frame {
            image,
            original: None,
            base_size,
            hdr: None,
        });
    }
    let original = if mode.has(Tool::Trace) {
        document
            .tools()
            .and_then(|s| s.trace.as_ref())
            .map(|trace| {
                let original = std::mem::replace(&mut image, trace.image.as_ref().clone());
                rotate(original, document.rotation())
            })
    } else {
        None
    };
    Ok(Frame {
        image: rotate(image, document.rotation()),
        original,
        base_size,
        hdr: None,
    })
}

/// Scale `image` down so its longest side is at most `side`.
fn fit(image: RgbaImage, side: u32) -> RgbaImage {
    let factor = (f64::from(side) / f64::from(image.width()))
        .min(f64::from(side) / f64::from(image.height()))
        .min(1.0);
    if factor >= 0.999 {
        return image;
    }
    let width = (f64::from(image.width()) * factor).round().max(1.0) as u32;
    let height = (f64::from(image.height()) * factor).round().max(1.0) as u32;
    crate::scale::scale(&image, width, height, crate::scale::Kernel::Area)
}

/// Render the full-resolution image for export or print, matching what
/// [`preview`] shows in `mode`.
///
/// Upright modes: stored pixels, with orientation left to metadata, unless
/// the user turned the view or `upright` is asked for (print). Modes with
/// image tools: exactly what was shown.
pub fn full(document: &Document, mode: Mode, upright: bool) -> Result<RgbaImage, String> {
    let control = WorkControl::unlimited();
    let image = recipe::render(document.source(), document.recipe(), workers(), &control)?;
    let mut image = adjusted(document, image)?;
    if mode.shows_upright() {
        if upright || document.rotation() != 0 {
            image = viewer_turn(document, image);
        }
        return Ok(image);
    }
    if mode.has(Tool::Filter) {
        image = with_filters(document, image)?;
    }
    if mode.has(Tool::Correction) {
        if let Some(corrected) = corrected(document, &image, (1.0, 1.0))? {
            image = corrected;
        }
    }
    Ok(rotate(image, document.rotation()))
}

/// Orientation to record in exported metadata, matching [`full`]: the
/// source's own when the viewer exports stored pixels, upright otherwise.
pub fn export_orientation(document: &Document, mode: Mode) -> codec::Orientation {
    if mode.shows_upright() && document.rotation() == 0 {
        document.entry.item.orientation()
    } else {
        codec::Orientation::NoTransforms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{document::Document, library};
    use image::ImageEncoder;

    /// A 2×1 PNG (red, blue) tagged "rotate 90° clockwise".
    fn rotated_png(directory: &std::path::Path) -> std::path::PathBuf {
        let pixels = [255, 0, 0, 255, 0, 0, 255, 255];
        let exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
        let mut bytes = Vec::new();
        let mut encoder = image::codecs::png::PngEncoder::new(&mut bytes);
        encoder.set_exif_metadata(exif).unwrap();
        encoder
            .write_image(&pixels, 2, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let path = directory.join("rotated.png");
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn open(path: &std::path::Path) -> Document {
        let entry = library::import_path(path).unwrap().remove(0);
        Document::open(entry, Default::default()).unwrap()
    }

    #[test]
    fn preview_crops_large_images_in_source_pixels() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("wide.png");
        image::RgbaImage::from_fn(3600, 100, |x, _| {
            image::Rgba(if x < 1800 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            })
        })
        .save(&path)
        .unwrap();
        let mut doc = open(&path);
        let mut recipe = doc.recipe().clone();
        recipe.steps.push(EditOp::Crop {
            x: 1800.0,
            y: 0.0,
            width: 1800.0,
            height: 100.0,
        });
        doc.commit(recipe, false);
        let frame = preview(&doc, Mode::Normal, &WorkControl::unlimited()).unwrap();
        assert_eq!(frame.image.dimensions(), (900, 50));
        assert!(frame
            .image
            .pixels()
            .all(|pixel| pixel.0 == [0, 0, 255, 255]));
    }

    #[test]
    fn viewer_turns_upright_editor_shows_stored_pixels() {
        let directory = tempfile::tempdir().unwrap();
        let mut doc = open(&rotated_png(directory.path()));
        let shown = preview(&doc, Mode::Normal, &WorkControl::unlimited()).unwrap();
        assert_eq!(shown.image.dimensions(), (1, 2));
        assert!(shown.original.is_none());
        doc.set_mode(Mode::Crop);
        let edited = preview(&doc, Mode::Crop, &WorkControl::unlimited()).unwrap();
        assert_eq!(edited.image.dimensions(), (2, 1));
        assert!(edited.original.is_none());
    }

    #[test]
    fn only_a_completed_trace_needs_a_second_image() {
        let directory = tempfile::tempdir().unwrap();
        let mut doc = open(&rotated_png(directory.path()));
        let control = WorkControl::unlimited();
        for mode in [Mode::Quick, Mode::Filter, Mode::Correction, Mode::Trace] {
            doc.set_mode(mode);
            assert!(
                preview(&doc, mode, &control).unwrap().original.is_none(),
                "{mode:?}"
            );
        }
        let before = preview(&doc, Mode::Trace, &control).unwrap().image;
        let traced = Arc::new(RgbaImage::new(2, 1));
        crate::tools::trace::keep(
            &mut doc,
            crate::tools::Trace {
                svg: String::new(),
                image: traced.clone(),
            },
        );
        let frame = preview(&doc, Mode::Trace, &control).unwrap();
        assert_eq!(frame.original, Some(before));
        assert_eq!(frame.image, *traced);
    }

    #[test]
    fn viewer_export_keeps_stored_pixels_until_turned() {
        let directory = tempfile::tempdir().unwrap();
        let mut doc = open(&rotated_png(directory.path()));
        assert_eq!(
            full(&doc, Mode::Normal, false).unwrap().dimensions(),
            (2, 1)
        );
        assert_eq!(
            export_orientation(&doc, Mode::Normal),
            codec::Orientation::Rotate90
        );
        assert_eq!(full(&doc, Mode::Normal, true).unwrap().dimensions(), (1, 2));
        doc.rotate(90, false);
        assert_eq!(
            full(&doc, Mode::Normal, false).unwrap().dimensions(),
            (2, 1)
        );
        assert_eq!(
            export_orientation(&doc, Mode::Normal),
            codec::Orientation::NoTransforms
        );
    }

    #[test]
    fn file_state_survives_paging_and_clears_on_discard() {
        use crate::{file_state::FileStates, tools};
        let directory = tempfile::tempdir().unwrap();
        let path = rotated_png(directory.path());
        let mut files = FileStates::default();
        let mut doc = open(&path);
        doc.rotate(90, Mode::Normal.tracks_changes());
        assert!(!doc.is_dirty());
        doc.set_mode(Mode::Crop);
        {
            tools::crop::select(&mut doc, Some([0.0, 0.0, 2.0, 2.0]));
            tools::crop::apply(&mut doc, (2, 2), Mode::Crop.tracks_changes())
        }
        .unwrap();
        assert!(doc.is_dirty());
        // Page away and back: recipe, history and dirtiness come back.
        let (key, state) = doc.into_state();
        files.put(key.clone(), state);
        assert_eq!(files.dirty(), vec![key.clone()]);
        let mut marks = crate::marks::Marks::default();
        assert!(marks.toggle(&path));
        let entry = library::import_path(&path).unwrap().remove(0);
        let mut doc = Document::open(entry, files.take(&key)).unwrap();
        assert!(doc.is_dirty());
        assert_eq!(doc.recipe().steps.len(), 2);
        assert!(doc.can_undo());
        // Not saving forgets every change of the file.
        doc.clear();
        assert!(!doc.is_dirty());
        assert!(doc.recipe().steps.is_empty());
        assert_eq!(doc.rotation(), 0);
        assert!(!doc.can_undo());
        files.clear_dirty();
        assert!(marks.contains(&path));
    }
}
