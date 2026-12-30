//! Perspective correction. The four corners are the tool's selection;
//! clearing it resets them to the whole image.
use crate::{document::Document, ops::correction};

/// Perspective correction being set up.
#[derive(Clone, Debug, PartialEq)]
pub struct CorrectionDraft {
    /// Corners in stored-pixel coordinates, clockwise from top-left.
    pub corners: [[f64; 2]; 4],
    pub perspective: bool,
    pub dewarp: bool,
    pub undo: Vec<[[f64; 2]; 4]>,
}

/// First start on a file detects the page; later starts keep the corners.
pub(super) fn start(document: &mut Document) -> Option<String> {
    if document
        .tools()
        .is_some_and(|settings| settings.correction.is_some())
    {
        return None;
    }
    Some(match begin(document) {
        Some(confidence) => format!("已检测四角（置信度 {:.0}%）", confidence * 100.0),
        None => "未检测到明显边缘，请手动放置四角".into(),
    })
}

pub(super) fn has_selection(document: &Document) -> bool {
    document
        .tools()
        .and_then(|settings| settings.correction.as_ref())
        .is_some_and(|draft| draft.corners != full_quad(document))
}

/// Step the corners back. Returns whether there was a step.
pub fn undo(document: &mut Document, tracked: bool) -> bool {
    let Some(draft) = document
        .file
        .tools
        .as_mut()
        .and_then(|t| t.correction.as_mut())
    else {
        return false;
    };
    let Some(previous) = draft.undo.pop() else {
        return false;
    };
    draft.corners = previous;
    super::touch(document, tracked);
    true
}

/// Move corner `index` to `point` (stored pixels). The first move of a drag
/// records an undo step (`begin`).
pub fn move_corner(
    document: &mut Document,
    index: usize,
    point: [f64; 2],
    begin: bool,
    tracked: bool,
) {
    if let Some(draft) = document.tools_mut().correction.as_mut() {
        if begin {
            draft.undo.push(draft.corners);
        }
        draft.corners[index] = point;
    }
    super::touch(document, tracked);
}

pub(super) fn clear_selection(document: &mut Document) {
    let quad = full_quad(document);
    if let Some(draft) = document.tools_mut().correction.as_mut() {
        draft.undo.push(draft.corners);
        draft.corners = quad;
    }
}

/// The whole image as a correction quad: no correction.
fn full_quad(document: &Document) -> [[f64; 2]; 4] {
    let (w, h) = (
        f64::from(document.source().width()),
        f64::from(document.source().height()),
    );
    [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]
}

/// Detect page corners on the preview and map
/// them to stored pixels. Returns the detection confidence, if any.
fn begin(document: &mut Document) -> Option<f64> {
    let source = document.source();
    let (full_w, full_h) = (source.width() as f64, source.height() as f64);
    let small = document.preview_source().clone();
    let (corners, confidence) = match correction::detect_page_corners(&small) {
        Some((found, confidence)) => {
            let sx = full_w / small.width() as f64;
            let sy = full_h / small.height() as f64;
            let mut corners = [[0.0; 2]; 4];
            for (index, point) in found.iter().enumerate() {
                corners[index] = [point[0] * sx, point[1] * sy];
            }
            (corners, Some(confidence))
        }
        None => (
            [
                [full_w * 0.04, full_h * 0.04],
                [full_w * 0.96, full_h * 0.04],
                [full_w * 0.96, full_h * 0.96],
                [full_w * 0.04, full_h * 0.96],
            ],
            None,
        ),
    };
    document.file.rotation = 0;
    document.tools_mut().correction = Some(CorrectionDraft {
        corners,
        perspective: true,
        dewarp: true,
        undo: Vec::new(),
    });
    confidence
}
