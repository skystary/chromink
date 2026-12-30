//! Artistic filters; their strengths live in the file's tool settings.
use crate::document::Document;

pub const FILTER_IDS: [&str; 6] = ["oil", "overprint", "pixel", "ascii", "blueline", "glass"];

/// Strength of filter `index` (0 = off).
pub fn strength(document: &Document, index: usize) -> f64 {
    document
        .tools()
        .map_or(0.0, |settings| settings.filters[index])
}

pub fn set_strength(document: &mut Document, index: usize, value: f64, tracked: bool) {
    document.tools_mut().filters[index] = value;
    super::touch(document, tracked);
}
