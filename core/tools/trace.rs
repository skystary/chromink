//! Colour reduction and SVG tracing. Runs on a worker; the result is kept in
//! the file's tool settings.
use crate::{
    control::WorkControl, document::Document, engine::Job, library::workers, raster::Scene,
    TraceOptions,
};
use image::RgbaImage;
use std::sync::Arc;

/// Result of the last trace: the SVG and its raster preview.
#[derive(Clone)]
pub struct Trace {
    pub svg: String,
    pub image: Arc<RgbaImage>,
}

/// Tracing always runs in the background.
pub(super) fn start(document: &Document, options: &TraceOptions) -> Job {
    Job::Trace(Box::new(document.clone()), Box::new(options.clone()))
}

/// Trace the edited image. Reads only; safe on a worker snapshot.
pub fn run(
    document: &Document,
    options: &TraceOptions,
    control: &WorkControl,
) -> Result<Trace, String> {
    options.validate()?;
    let traced =
        crate::ops::pipeline::render(document.source(), document.recipe(), workers(), control)?;
    let traced = crate::trace_document(&traced, options, workers(), control)?;
    let scene = Scene::compile(&traced, control)?;
    let factor = (1600.0 / scene.width as f64)
        .min(1600.0 / scene.height as f64)
        .min(1.0);
    let width = (scene.width as f64 * factor).round().max(1.0) as u32;
    let height = (scene.height as f64 * factor).round().max(1.0) as u32;
    let image = scene.render(
        width,
        height,
        (0.0, 0.0),
        (width as f32, height as f32),
        workers(),
        control,
    )?;
    Ok(Trace {
        svg: traced.svg,
        image: Arc::new(image),
    })
}

/// Keep a trace result produced by [`run`].
pub fn keep(document: &mut Document, trace: Trace) {
    document.tools_mut().trace = Some(trace);
}
