//! Export: naming, rendering and encoding with source metadata; files are
//! written by `storage`. Runs on a worker through `engine`.
use crate::{document::Document, mode::Mode, pipeline, storage, tools::Tool};
use chromink_codec as codec;
use std::path::{Path, PathBuf};

/// User export settings (format, quality, scale, resampling, suffix).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub format: String,
    pub quality: u8,
    /// Uniform scale in percent; 0 or 100 keeps the size.
    pub scale: f64,
    pub filter: String,
    pub suffix: String,
}

/// Where an export goes, decided before any pixels are rendered.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Default file name, `{stem}{page}{suffix}.{ext}`.
    pub file_name: String,
    /// Canonical extension of the chosen format.
    pub extension: &'static str,
    /// Folder of the source file (or of its archive).
    pub directory: Option<PathBuf>,
    /// The source is inside an archive and must never be overwritten.
    pub in_archive: bool,
}

/// Where to write: a path chosen by the user, or the planned default.
#[derive(Clone, Debug)]
pub enum Target {
    /// The planned name beside the source (overwrites when it is the source).
    Planned,
    /// The planned name, numbered if it exists: never overwrites.
    Fresh,
    Path(PathBuf),
}

/// Name and place an export of `document` made in `mode`.
pub fn plan(document: &Document, mode: Mode, settings: &Settings) -> Result<Plan, String> {
    let entry = &document.entry;
    let extension = export_extension(&settings.format.to_ascii_lowercase())?;
    let mut suffix = settings.suffix.clone();
    if suffix.is_empty() {
        if mode.has(Tool::Filter) {
            suffix = "_flt".into();
        } else if mode.has(Tool::Correction) {
            suffix = "_cor".into();
        }
    }
    let mut base = entry
        .path
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".into());
    if let Some((page, image)) = entry.page() {
        base.push_str(&format!("_page{}_image{}", page + 1, image + 1));
    } else if let Some(frame) = entry.frame() {
        base.push_str(&format!("_frame{}", frame + 1));
    }
    // Overwrite only when the source really is the export format; keep its
    // own spelling of the extension then.
    let same_format = export_extension(entry.item.format().extensions()[0])
        .is_ok_and(|source| source == extension);
    let output_ext = match entry.path.extension() {
        Some(source) if suffix.is_empty() && same_format => source.to_string_lossy().into_owned(),
        _ => extension.to_owned(),
    };
    let host = codec::host_file(&entry.path);
    Ok(Plan {
        file_name: format!("{base}{suffix}.{output_ext}"),
        extension,
        directory: host.parent().map(Path::to_path_buf),
        in_archive: entry.in_archive(),
    })
}

/// Render, scale, encode and write one export. Returns the written path.
pub fn export(
    document: &Document,
    mode: Mode,
    settings: &Settings,
    target: &Target,
) -> Result<PathBuf, String> {
    let plan = plan(document, mode, settings)?;
    let mut image = pipeline::full(document, mode, false)?;
    if settings.scale > 0.0 && (settings.scale - 100.0).abs() > 1e-6 {
        let factor = settings.scale / 100.0;
        let width = (image.width() as f64 * factor).round().max(1.0) as u32;
        let height = (image.height() as f64 * factor).round().max(1.0) as u32;
        if width > 30000 || height > 30000 {
            return Err("缩放后的尺寸过大".into());
        }
        if (width, height) != image.dimensions() {
            image = crate::scale::scale(
                &image,
                width,
                height,
                crate::scale::Kernel::from_id(&settings.filter),
            );
        }
    }
    let entry = &document.entry;
    let orientation = pipeline::export_orientation(document, mode);
    let (_, bytes) = encode_export(
        &image,
        &settings.format.to_ascii_lowercase(),
        settings.quality,
        Some((&entry.path, orientation)),
    )?;
    let directory = plan.directory.clone().ok_or("无法定位保存文件夹")?;
    let path = match target {
        Target::Path(path) => path.clone(),
        // Archive members are never overwritten: save beside the archive
        // under a name that does not exist yet.
        Target::Fresh | Target::Planned if plan.in_archive || matches!(target, Target::Fresh) => {
            let (stem, extension) = plan
                .file_name
                .rsplit_once('.')
                .unwrap_or((&plan.file_name, plan.extension));
            return storage::write_unique(&directory, stem, extension, &bytes);
        }
        Target::Planned | Target::Fresh => directory.join(&plan.file_name),
    };
    let modified = std::fs::metadata(&entry.path)
        .and_then(|metadata| metadata.modified())
        .ok();
    storage::write(&path, &bytes, storage::Existing::Replace, modified)?;
    // The written file must be an image this application can read again.
    if codec::detect(&path).is_none() {
        return Err(format!("保存后校验失败：{} 无法识别为图片", path.display()));
    }
    Ok(path)
}

pub fn export_extension(format: &str) -> Result<&'static str, String> {
    match format {
        "jpeg" | "jpg" => Ok("jpg"),
        "png" => Ok("png"),
        "webp" => Ok("webp"),
        _ => Err("不支持的导出格式".into()),
    }
}

/// Encode an export; with `source`, its ICC profile, EXIF and text metadata
/// are carried over and the orientation states how `image` must be turned
/// to display upright (see `chromink_codec::encode`).
pub fn encode_export(
    image: &image::RgbaImage,
    format: &str,
    quality: u8,
    source: Option<(&Path, codec::Orientation)>,
) -> Result<(String, Vec<u8>), String> {
    let encoded = codec::encode(image, format, quality, source)?;
    Ok((encoded.extension().to_string(), encoded.into_bytes()))
}

pub fn output_name(path: &Path, o: &crate::TraceOptions) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let colors = format!("c{}_{}", o.colors, o.dither);
    format!(
        "{stem}_{colors}_{}_p{}_D{}_S{}_O{}_{}_{}",
        match o.quantization.as_str() {
            "wl" => format!("wl-{}", o.lloyd_iterations),
            "vc" => format!(
                "vc-{}-{}",
                o.vecline_strategy,
                if o.vecline_strategy == "mean" {
                    o.vecline_iterations
                } else {
                    0
                }
            ),
            _ => o.quantization.clone(),
        },
        o.prescale,
        o.despeckle,
        o.smooth_corners,
        o.optimize_paths,
        if o.stacked { "stack" } else { "flat" },
        if o.tracing == "vecline" {
            format!(
                "vc-{}-{}-t{}-f{}-a{}-o{}-g{}",
                o.vecline_trace.vc_mode,
                o.vecline_trace.vc_preset,
                o.vecline_trace.vc_tolerance,
                o.vecline_trace.vc_fit_error,
                o.vecline_trace.vc_min_area,
                o.vecline_trace.vc_optimize_error,
                o.vecline_trace.vc_gradients as u8
            )
        } else {
            "potrace".into()
        },
    )
}
