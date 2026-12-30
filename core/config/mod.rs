//! One parameter set per physical source file. Only configuration is persisted.
//! The file is a small INI document.
pub mod ini;

use self::ini::{parse_bool, Ini, IniWriter};
use crate::TraceOptions;
use std::{
    io::Read,
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    pub format: String,
    pub quality: u8,
    /// Uniform scale in percent. 0 disables resizing; pixel entry in the UI is
    /// converted from the source's shortest side before being stored here.
    pub scale: f64,
    pub filter: String,
    /// Appended to the source stem. Empty means overwrite the source file.
    pub suffix: String,
}
impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: "jpeg".into(),
            quality: 95,
            scale: 100.0,
            filter: "lanczos3".into(),
            suffix: String::new(),
        }
    }
}
pub fn sanitize_suffix(value: &str) -> String {
    let mut result = String::new();
    for character in value.chars().take(80) {
        if !character.is_control() && !"<>:\"/\\|?*".contains(character) {
            result.push(character);
        }
    }
    result.trim().to_owned()
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub path: PathBuf,
    pub item: Option<(u32, u32)>,
}
#[derive(Clone)]
pub struct File {
    pub path: PathBuf,
    pub options: TraceOptions,
    pub items: Vec<Option<(u32, u32)>>,
}
#[derive(Clone)]
pub struct Config {
    pub version: u32,
    pub files: Vec<File>,
    pub selected: Option<Selection>,
    /// Last folder shown by the full-window gallery. The viewer may show a
    /// different source after a direct launch, so this is stored separately.
    pub gallery_dir: Option<PathBuf>,
    pub export: ExportSettings,
    pub quick_folders: Vec<Option<PathBuf>>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            version: 2,
            files: Vec::new(),
            selected: None,
            gallery_dir: None,
            export: ExportSettings::default(),
            quick_folders: Vec::new(),
        }
    }
}
pub fn default_options() -> TraceOptions {
    TraceOptions {
        colors: 3,
        ..Default::default()
    }
}
impl Config {
    pub fn options(&self, path: &Path) -> TraceOptions {
        self.files
            .iter()
            .find(|f| f.path == path)
            .map(|f| f.options.clone())
            .unwrap_or_else(default_options)
    }
}

pub fn path() -> PathBuf {
    application_directory().join("chromink.ini")
}
/// Configuration lives next to the application. For a macOS `.app` bundle this
/// is the directory containing the bundle, not a read-only path inside it.
fn application_directory() -> PathBuf {
    let executable = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("Chromink"));
    directory_for_executable(&executable)
}
fn directory_for_executable(executable: &Path) -> PathBuf {
    for ancestor in executable.ancestors() {
        if ancestor
            .extension()
            .is_some_and(|extension| extension == "app")
        {
            if let Some(parent) = ancestor.parent() {
                return parent.to_path_buf();
            }
        }
    }
    executable
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}
const MAX_CONFIG_BYTES: u64 = 8 << 20;

pub fn load(path: &Path) -> Result<Config, String> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e.to_string()),
    };
    let text =
        std::io::read_to_string(file.take(MAX_CONFIG_BYTES + 1)).map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_CONFIG_BYTES {
        return Err("恢复配置超过 8 MB 上限".into());
    }
    let config = parse_ini(&text).map_err(|error| format!("恢复配置无效：{error}"))?;
    Ok(normalize(config))
}

fn normalize(mut config: Config) -> Config {
    config.version = 2;
    config.export.format = config.export.format.to_ascii_lowercase();
    if !["jpeg", "png", "webp"].contains(&config.export.format.as_str()) {
        config.export.format = "jpeg".into();
    }
    config.export.quality = config.export.quality.clamp(1, 100);
    config.export.scale = if config.export.scale.is_finite() {
        config.export.scale.clamp(0.0, 2000.0)
    } else {
        100.0
    };
    if !["lanczos3", "catmullrom", "gaussian", "triangle", "nearest"]
        .contains(&config.export.filter.as_str())
    {
        config.export.filter = "lanczos3".into();
    }
    config.export.suffix = sanitize_suffix(&config.export.suffix);
    for file in &mut config.files {
        file.options.colors = file.options.colors.clamp(1, 32);
        if ["as", "nq", "km"].contains(&file.options.quantization.as_str()) {
            file.options.quantization = "wl".into();
        }
        file.options.vecline_iterations = file.options.vecline_iterations.min(32);
        file.options.lloyd_iterations = file.options.lloyd_iterations.min(32);
        if !["mean", "dominant", "median"].contains(&file.options.vecline_strategy.as_str()) {
            file.options.vecline_strategy = "mean".into();
        }
        if file.options.transparency == "transparent" {
            file.options.transparency = "off".into();
        }
        file.options.prescale = file.options.prescale.clamp(0.5, 8.);
        file.options.smooth_corners = file.options.smooth_corners.clamp(0., 1.3);
        if file.path.extension().is_some_and(|e| {
            e.eq_ignore_ascii_case("gif")
                || e.eq_ignore_ascii_case("tif")
                || e.eq_ignore_ascii_case("tiff")
        }) {
            for item in &mut file.items {
                if item.is_none() {
                    *item = Some((0, u32::MAX));
                }
            }
        }
    }
    let mut unique = std::collections::HashSet::new();
    config.files.retain(|file| {
        file.path.is_absolute()
            && file.options.validate().is_ok()
            && unique.insert(file.path.clone())
    });
    config
}
pub fn save(path: &Path, config: &Config) -> Result<(), String> {
    let parent = path.parent().ok_or("配置路径无效")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let text = write_ini(config);
    if text.len() as u64 > MAX_CONFIG_BYTES {
        return Err("配置超过 8 MB 上限，原配置已保留".into());
    }
    crate::storage::write(
        path,
        text.as_bytes(),
        crate::storage::Existing::Replace,
        None,
    )
}

fn write_ini(config: &Config) -> String {
    let mut writer = IniWriter::new();
    writer.section("meta");
    writer.set("version", config.version);
    writer.section("export");
    writer.set("format", &config.export.format);
    writer.set("quality", config.export.quality);
    writer.set("scale", config.export.scale);
    writer.set("filter", &config.export.filter);
    writer.set("suffix", &config.export.suffix);
    writer.section("selected");
    match &config.selected {
        Some(selection) => {
            writer.set("path", selection.path.display());
            writer.set("item", write_item(selection.item));
        }
        None => {
            writer.set("path", "");
            writer.set("item", "-");
        }
    }
    writer.section("gallery");
    writer.set_optional(
        "dir",
        config
            .gallery_dir
            .as_ref()
            .map(|path| path.to_string_lossy())
            .as_deref(),
    );
    writer.section("quick");
    for (index, folder) in config.quick_folders.iter().enumerate().take(5) {
        writer.set_optional(
            &index.to_string(),
            folder
                .as_ref()
                .map(|path| path.to_string_lossy())
                .as_deref(),
        );
    }
    for (index, file) in config.files.iter().enumerate() {
        writer.section(&format!("file.{index}"));
        writer.set("path", file.path.display());
        writer.set("items", write_items(&file.items));
        write_options(&mut writer, &file.options);
    }
    writer.finish()
}

fn parse_ini(text: &str) -> Result<Config, String> {
    let ini = Ini::parse(text);
    let mut config = Config::default();
    if let Some(value) = ini.value("meta", "version") {
        config.version = value.parse().unwrap_or(2);
    }
    if ini.has_section("export") {
        config.export = parse_export(&ini, "export");
    }
    if ini.has_section("selected") {
        let path = ini.value("selected", "path").unwrap_or("").trim();
        if !path.is_empty() {
            config.selected = Some(Selection {
                path: PathBuf::from(path),
                item: parse_item(ini.value("selected", "item").unwrap_or("-")),
            });
        }
    }
    if let Some(dir) = ini.value("gallery", "dir") {
        if !dir.is_empty() && dir != "-" {
            config.gallery_dir = Some(PathBuf::from(dir));
        }
    }
    if ini.has_section("quick") {
        let mut folders = vec![None; 5];
        for (key, value) in ini.section_entries("quick") {
            let Ok(index) = key.parse::<usize>() else {
                continue;
            };
            if index < folders.len() && value != "-" && !value.is_empty() {
                folders[index] = Some(PathBuf::from(value));
            }
        }
        config.quick_folders = folders;
    }
    let mut indices: Vec<usize> = ini
        .sections_starting_with("file.")
        .filter_map(|name| {
            name.strip_prefix("file.")
                .and_then(|index| index.parse().ok())
        })
        .collect();
    indices.sort_unstable();
    for index in indices {
        let section = format!("file.{index}");
        let path = ini.value(&section, "path").unwrap_or("").trim();
        if path.is_empty() {
            continue;
        }
        let mut options = TraceOptions::default();
        read_options(&ini, &section, &mut options);
        let items = ini
            .value(&section, "items")
            .map(parse_items)
            .unwrap_or_default();
        config.files.push(File {
            path: PathBuf::from(path),
            options,
            items,
        });
    }
    Ok(config)
}

fn parse_export(ini: &Ini, section: &str) -> ExportSettings {
    let mut export = ExportSettings::default();
    if let Some(value) = ini.value(section, "format") {
        export.format = value.to_owned();
    }
    read_no(ini, section, "quality", &mut export.quality);
    read_no(ini, section, "scale", &mut export.scale);
    if let Some(value) = ini.value(section, "filter") {
        export.filter = value.to_owned();
    }
    if let Some(value) = ini.value(section, "suffix") {
        export.suffix = value.to_owned();
    }
    export
}

fn write_options(writer: &mut IniWriter, options: &TraceOptions) {
    writer.set("colors", options.colors);
    writer.set("quantization", &options.quantization);
    writer.set("dither", &options.dither);
    writer.set("prescale", options.prescale);
    writer.set("despeckle", options.despeckle);
    writer.set("smooth_corners", options.smooth_corners);
    writer.set("optimize_paths", options.optimize_paths);
    writer.set("stacked", u8::from(options.stacked));
    writer.set("transparency", &options.transparency);
    writer.set("lloyd_iterations", options.lloyd_iterations);
    writer.set("vecline_iterations", options.vecline_iterations);
    writer.set("vecline_strategy", &options.vecline_strategy);
    writer.set("tracing", &options.tracing);
    writer.set("mono_threshold", &options.mono_threshold);
    writer.set("mono_cutoff", options.mono_cutoff);
    writer.set("mono_invert", u8::from(options.mono_invert));
    writer.set("mono_adaptive_window", options.mono_adaptive_window);
    writer.set("mono_adaptive_percent", options.mono_adaptive_percent);
    let vc = &options.vecline_trace;
    writer.set("vc_mode", &vc.vc_mode);
    writer.set("vc_preset", &vc.vc_preset);
    writer.set("vc_tolerance", vc.vc_tolerance);
    writer.set("vc_fit_error", vc.vc_fit_error);
    writer.set("vc_corner_angle", vc.vc_corner_angle);
    writer.set("vc_polygon_only", u8::from(vc.vc_polygon_only));
    writer.set("vc_optimize", u8::from(vc.vc_optimize));
    writer.set("vc_optimize_error", vc.vc_optimize_error);
    writer.set("vc_lattice_simplify", u8::from(vc.vc_lattice_simplify));
    writer.set("vc_lattice_band", vc.vc_lattice_band);
    writer.set("vc_regularise", vc.vc_regularise);
    writer.set("vc_regularise_band", vc.vc_regularise_band);
    writer.set("vc_right_angle", u8::from(vc.vc_right_angle));
    writer.set("vc_right_angle_threshold", vc.vc_right_angle_threshold);
    writer.set("vc_speckle_scope", &vc.vc_speckle_scope);
    writer.set("vc_turn_policy", &vc.vc_turn_policy);
    writer.set("vc_min_area", vc.vc_min_area);
    writer.set("vc_alpha_levels", vc.vc_alpha_levels);
    writer.set("vc_blur", vc.vc_blur);
    writer.set("vc_blur_delta", vc.vc_blur_delta);
    writer.set("vc_precision", vc.vc_precision);
    writer.set("vc_subpixel", u8::from(vc.vc_subpixel));
    writer.set("vc_smooth", vc.vc_smooth);
    writer.set("vc_segment", vc.vc_segment);
    writer.set("vc_quadratics", u8::from(vc.vc_quadratics));
    writer.set("vc_mosaic", u8::from(vc.vc_mosaic));
    writer.set("vc_underpaint", u8::from(vc.vc_underpaint));
    writer.set("vc_interpolate", u8::from(vc.vc_interpolate));
    writer.set("vc_interpolate_width", vc.vc_interpolate_width);
    writer.set("vc_extend_under", u8::from(vc.vc_extend_under));
    writer.set("vc_gradients", u8::from(vc.vc_gradients));
    writer.set("vc_gradient_min_area", vc.vc_gradient_min_area);
    writer.set("vc_gradient_step_max", vc.vc_gradient_step_max);
    writer.set("vc_gradient_margin", vc.vc_gradient_margin);
    writer.set("vc_gradient_max_error", vc.vc_gradient_max_error);
    writer.set("vc_gradient_stops", vc.vc_gradient_stops);
    writer.set("vc_stroke_width", vc.vc_stroke_width);
    writer.set("vc_segment_min_region", vc.vc_segment_min_region);
}

fn read_options(ini: &Ini, section: &str, options: &mut TraceOptions) {
    read_no(ini, section, "colors", &mut options.colors);
    read_string(ini, section, "quantization", &mut options.quantization);
    read_string(ini, section, "dither", &mut options.dither);
    read_no(ini, section, "prescale", &mut options.prescale);
    read_no(ini, section, "despeckle", &mut options.despeckle);
    read_no(ini, section, "smooth_corners", &mut options.smooth_corners);
    read_no(ini, section, "optimize_paths", &mut options.optimize_paths);
    read_bool_value(ini, section, "stacked", &mut options.stacked);
    read_string(ini, section, "transparency", &mut options.transparency);
    read_no(
        ini,
        section,
        "lloyd_iterations",
        &mut options.lloyd_iterations,
    );
    read_no(
        ini,
        section,
        "vecline_iterations",
        &mut options.vecline_iterations,
    );
    read_string(
        ini,
        section,
        "vecline_strategy",
        &mut options.vecline_strategy,
    );
    read_string(ini, section, "tracing", &mut options.tracing);
    read_string(ini, section, "mono_threshold", &mut options.mono_threshold);
    read_no(ini, section, "mono_cutoff", &mut options.mono_cutoff);
    read_bool_value(ini, section, "mono_invert", &mut options.mono_invert);
    read_no(
        ini,
        section,
        "mono_adaptive_window",
        &mut options.mono_adaptive_window,
    );
    read_no(
        ini,
        section,
        "mono_adaptive_percent",
        &mut options.mono_adaptive_percent,
    );
    let vc = &mut options.vecline_trace;
    read_string(ini, section, "vc_mode", &mut vc.vc_mode);
    read_string(ini, section, "vc_preset", &mut vc.vc_preset);
    read_no(ini, section, "vc_tolerance", &mut vc.vc_tolerance);
    read_no(ini, section, "vc_fit_error", &mut vc.vc_fit_error);
    read_no(ini, section, "vc_corner_angle", &mut vc.vc_corner_angle);
    read_bool_value(ini, section, "vc_polygon_only", &mut vc.vc_polygon_only);
    read_bool_value(ini, section, "vc_optimize", &mut vc.vc_optimize);
    read_no(ini, section, "vc_optimize_error", &mut vc.vc_optimize_error);
    read_bool_value(
        ini,
        section,
        "vc_lattice_simplify",
        &mut vc.vc_lattice_simplify,
    );
    read_no(ini, section, "vc_lattice_band", &mut vc.vc_lattice_band);
    read_no(ini, section, "vc_regularise", &mut vc.vc_regularise);
    read_no(
        ini,
        section,
        "vc_regularise_band",
        &mut vc.vc_regularise_band,
    );
    read_bool_value(ini, section, "vc_right_angle", &mut vc.vc_right_angle);
    read_no(
        ini,
        section,
        "vc_right_angle_threshold",
        &mut vc.vc_right_angle_threshold,
    );
    read_string(ini, section, "vc_speckle_scope", &mut vc.vc_speckle_scope);
    read_string(ini, section, "vc_turn_policy", &mut vc.vc_turn_policy);
    read_no(ini, section, "vc_min_area", &mut vc.vc_min_area);
    read_no(ini, section, "vc_alpha_levels", &mut vc.vc_alpha_levels);
    read_no(ini, section, "vc_blur", &mut vc.vc_blur);
    read_no(ini, section, "vc_blur_delta", &mut vc.vc_blur_delta);
    read_no(ini, section, "vc_precision", &mut vc.vc_precision);
    read_bool_value(ini, section, "vc_subpixel", &mut vc.vc_subpixel);
    read_no(ini, section, "vc_smooth", &mut vc.vc_smooth);
    read_no(ini, section, "vc_segment", &mut vc.vc_segment);
    read_bool_value(ini, section, "vc_quadratics", &mut vc.vc_quadratics);
    read_bool_value(ini, section, "vc_mosaic", &mut vc.vc_mosaic);
    read_bool_value(ini, section, "vc_underpaint", &mut vc.vc_underpaint);
    read_bool_value(ini, section, "vc_interpolate", &mut vc.vc_interpolate);
    read_no(
        ini,
        section,
        "vc_interpolate_width",
        &mut vc.vc_interpolate_width,
    );
    read_bool_value(ini, section, "vc_extend_under", &mut vc.vc_extend_under);
    read_bool_value(ini, section, "vc_gradients", &mut vc.vc_gradients);
    read_no(
        ini,
        section,
        "vc_gradient_min_area",
        &mut vc.vc_gradient_min_area,
    );
    read_no(
        ini,
        section,
        "vc_gradient_step_max",
        &mut vc.vc_gradient_step_max,
    );
    read_no(
        ini,
        section,
        "vc_gradient_margin",
        &mut vc.vc_gradient_margin,
    );
    read_no(
        ini,
        section,
        "vc_gradient_max_error",
        &mut vc.vc_gradient_max_error,
    );
    read_no(ini, section, "vc_gradient_stops", &mut vc.vc_gradient_stops);
    read_no(ini, section, "vc_stroke_width", &mut vc.vc_stroke_width);
    read_no(
        ini,
        section,
        "vc_segment_min_region",
        &mut vc.vc_segment_min_region,
    );
}

fn read_string(ini: &Ini, section: &str, key: &str, value: &mut String) {
    if let Some(next) = ini.value(section, key) {
        *value = next.to_owned();
    }
}
fn read_no<T: FromStr>(ini: &Ini, section: &str, key: &str, value: &mut T) {
    if let Some(next) = ini.value(section, key).and_then(|s| s.parse().ok()) {
        *value = next;
    }
}
fn read_bool_value(ini: &Ini, section: &str, key: &str, value: &mut bool) {
    if let Some(next) = ini.value(section, key).and_then(parse_bool) {
        *value = next;
    }
}
fn write_item(item: Option<(u32, u32)>) -> String {
    match item {
        Some((page, ordinal)) => format!("{page}:{ordinal}"),
        None => "-".into(),
    }
}
fn parse_item(value: &str) -> Option<(u32, u32)> {
    let (page, ordinal) = value.trim().split_once(':')?;
    Some((page.parse().ok()?, ordinal.parse().ok()?))
}
fn write_items(items: &[Option<(u32, u32)>]) -> String {
    items
        .iter()
        .map(|item| write_item(*item))
        .collect::<Vec<_>>()
        .join(",")
}
fn parse_items(value: &str) -> Vec<Option<(u32, u32)>> {
    if value.trim().is_empty() {
        return Vec::new();
    }
    value.split(',').map(parse_item).collect()
}

#[cfg(test)]
mod tests;
