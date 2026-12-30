//! Parameter values behind the toolbar buttons: read, write, reset and
//! step. Changing one re-renders, re-runs the tool or saves the settings.
use super::Controller;
use crate::{
    config,
    params::{filter_index, trim_number, Field, FieldKind},
    tools::{self, CorrectionDraft, Tool},
};

fn on_off(value: bool) -> String {
    if value { "开" } else { "关" }.to_string()
}

fn filter_value(value: f64) -> String {
    if value <= 0.0 {
        "关闭".to_string()
    } else {
        trim_number(value)
    }
}

impl Controller {
    pub fn set_field_text(&mut self, field: Field, text: &str) -> Result<(), String> {
        let text = text.trim();
        if field == Field::ExportSuffix {
            self.export.suffix = config::sanitize_suffix(text);
            return Ok(());
        }
        if field == Field::ExportScale {
            let percent = text.strip_suffix('%');
            let value = if let Some(percent) = percent {
                percent.trim().parse::<f64>()
            } else if let Ok(pixels) = text.trim_end_matches("px").trim().parse::<f64>() {
                let (width, height) = self.source_size();
                let shortest = width.min(height).max(1.0);
                Ok(pixels / shortest * 100.0)
            } else {
                return Err("请输入百分比或像素值，例如 50% 或 800".into());
            };
            let value = value.map_err(|_| "请输入百分比或像素值，例如 50% 或 800".to_string())?;
            if !value.is_finite() || !(0.0..=2000.0).contains(&value) {
                return Err("缩放范围 0–2000%".into());
            }
            self.export.scale = (value * 10.0).round() / 10.0;
            return Ok(());
        }
        let value = text
            .parse::<f64>()
            .map_err(|_| "请输入有效数字".to_string())?;
        let (min, max) = field.range();
        if !value.is_finite() || value < min || value > max {
            return Err(format!("范围 {min}–{max}"));
        }
        self.set_field_number(field, value);
        Ok(())
    }

    pub fn set_field_number(&mut self, field: Field, value: f64) {
        match field {
            Field::ExportQuality => self.export.quality = value.round().clamp(1.0, 100.0) as u8,
            Field::ExportScale => self.export.scale = value.clamp(0.0, 2000.0),
            Field::Blur => self.adjust.blur = value.clamp(0.0, 10.0),
            Field::Colors => self.options.colors = value.round().clamp(1.0, 32.0) as u16,
            Field::Prescale => self.options.prescale = value.clamp(0.5, 8.0),
            Field::VeclineIterations => {
                self.options.vecline_iterations = value.round().clamp(0.0, 32.0) as u8
            }
            Field::Despeckle => self.options.despeckle = value.round().clamp(0.0, 1000.0) as usize,
            Field::SmoothCorners => self.options.smooth_corners = value.clamp(0.0, 1.3),
            Field::OptimizePaths => self.options.optimize_paths = value.clamp(0.0, 5.0),
            Field::MonoCutoff => self.options.mono_cutoff = value.round().clamp(0.0, 255.0) as u8,
            Field::VcTolerance => self.options.vecline_trace.vc_tolerance = value.clamp(0.0, 10.0),
            Field::VcFitError => self.options.vecline_trace.vc_fit_error = value.clamp(0.0, 10.0),
            Field::VcOptimizeError => {
                self.options.vecline_trace.vc_optimize_error = value.clamp(0.0, 10.0)
            }
            Field::VcMinArea => {
                self.options.vecline_trace.vc_min_area = value.round().clamp(0.0, 100000.0) as u32
            }
            Field::LloydIterations => {
                self.options.lloyd_iterations = value.round().clamp(0.0, 32.0) as u8
            }
            Field::FilterOil
            | Field::FilterOverprint
            | Field::FilterPixel
            | Field::FilterAscii
            | Field::FilterBlueline
            | Field::FilterGlass => {
                let (min, max) = field.range();
                self.set_filter(filter_index(field), value.clamp(min, max));
            }
            _ => {}
        }
    }

    pub fn after_field_change(&mut self, field: Field) {
        if matches!(
            field,
            Field::ExportFormat
                | Field::ExportQuality
                | Field::ExportScale
                | Field::ExportFilter
                | Field::ExportSuffix
        ) {
            self.save_session();
            return;
        }
        if matches!(field, Field::Blur | Field::AutoColor | Field::Grayscale) {
            self.refresh();
            return;
        }
        if matches!(
            field,
            Field::FilterOil
                | Field::FilterOverprint
                | Field::FilterPixel
                | Field::FilterAscii
                | Field::FilterBlueline
                | Field::FilterGlass
        ) {
            self.refresh();
            return;
        }
        if field == Field::CorrectionPerspective || field == Field::CorrectionDewarp {
            self.refresh();
            return;
        }
        // Trace parameters: remember them for the file and trace again.
        if self.mode.has(Tool::Trace) {
            self.remember_options();
            self.trigger();
        }
    }

    fn set_correction(&mut self, change: impl FnOnce(&mut CorrectionDraft)) {
        let tracked = self.tracked();
        if let Some(doc) = self.doc.as_mut() {
            if let Some(draft) = doc.tools_mut().correction.as_mut() {
                change(draft);
                tools::touch(doc, tracked);
            }
        }
    }

    pub fn filter_field_value(&self, field: Field) -> f64 {
        self.filter(filter_index(field))
    }

    /// Strength of filter `index` (0 when off).
    pub fn filter(&self, index: usize) -> f64 {
        self.doc
            .as_ref()
            .map_or(0.0, |doc| tools::filter::strength(doc, index))
    }

    pub fn set_filter(&mut self, index: usize, value: f64) {
        let tracked = self.tracked();
        if let Some(doc) = self.doc.as_mut() {
            tools::filter::set_strength(doc, index, value, tracked);
        }
    }

    pub fn perspective(&self) -> bool {
        self.correction().is_some_and(|draft| draft.perspective)
    }

    pub fn dewarp(&self) -> bool {
        self.correction().is_some_and(|draft| draft.dewarp)
    }

    pub fn field_number(&self, field: Field) -> f64 {
        match field {
            Field::ExportQuality => self.export.quality as f64,
            Field::ExportScale => self.export.scale,
            Field::Blur => self.adjust.blur,
            Field::Colors => self.options.colors as f64,
            Field::Prescale => self.options.prescale,
            Field::VeclineIterations => self.options.vecline_iterations as f64,
            Field::Despeckle => self.options.despeckle as f64,
            Field::SmoothCorners => self.options.smooth_corners,
            Field::OptimizePaths => self.options.optimize_paths,
            Field::MonoCutoff => self.options.mono_cutoff as f64,
            Field::VcTolerance => self.options.vecline_trace.vc_tolerance,
            Field::VcFitError => self.options.vecline_trace.vc_fit_error,
            Field::VcOptimizeError => self.options.vecline_trace.vc_optimize_error,
            Field::VcMinArea => self.options.vecline_trace.vc_min_area as f64,
            Field::LloydIterations => self.options.lloyd_iterations as f64,
            Field::FilterOil
            | Field::FilterOverprint
            | Field::FilterPixel
            | Field::FilterAscii
            | Field::FilterBlueline
            | Field::FilterGlass => self.filter_field_value(field),
            _ => 0.0,
        }
    }

    pub fn field_bool(&self, field: Field) -> bool {
        match field {
            Field::AutoColor => self.adjust.auto_color,
            Field::Grayscale => self.adjust.grayscale,
            Field::CorrectionPerspective => self.perspective(),
            Field::CorrectionDewarp => self.dewarp(),
            Field::VcGradients => self.options.vecline_trace.vc_gradients,
            _ => false,
        }
    }

    pub fn field_text(&self, field: Field) -> String {
        match field {
            Field::ExportFormat => self.export.format.to_ascii_uppercase(),
            Field::ExportQuality => self.export.quality.to_string(),
            Field::ExportScale => {
                if self.export.scale <= 0.0 {
                    "关闭".into()
                } else {
                    format!("{}%", trim_number(self.export.scale))
                }
            }
            Field::ExportFilter => match self.export.filter.as_str() {
                "lanczos3" => "Lanczos3".into(),
                "catmullrom" => "CatmullRom".into(),
                "gaussian" => "Gaussian".into(),
                "triangle" => "Triangle".into(),
                "nearest" => "Nearest".into(),
                other => other.into(),
            },
            Field::ExportSuffix => {
                if self.export.suffix.is_empty() {
                    "空".into()
                } else {
                    self.export.suffix.clone()
                }
            }
            Field::AutoColor => on_off(self.adjust.auto_color),
            Field::Grayscale => on_off(self.adjust.grayscale),
            Field::Blur => trim_number(self.adjust.blur),
            Field::Colors => self.options.colors.to_string(),
            Field::Prescale => trim_number(self.options.prescale),
            Field::Quantization => match self.options.quantization.as_str() {
                "vc" => "Vecline Lloyd".into(),
                "wl" => "Oklab Wu + Lloyd".into(),
                _ => "Median cut".into(),
            },
            Field::Dither => match self.options.dither.as_str() {
                "floydsteinberg" => "Floyd–Steinberg".into(),
                "riemersma" => "Riemersma".into(),
                _ => "关闭".into(),
            },
            Field::Tracing => match self.options.tracing.as_str() {
                "vecline" => "Vecline".into(),
                _ => "Potrace".into(),
            },
            Field::VeclineIterations => self.options.vecline_iterations.to_string(),
            Field::Despeckle => self.options.despeckle.to_string(),
            Field::SmoothCorners => trim_number(self.options.smooth_corners),
            Field::OptimizePaths => trim_number(self.options.optimize_paths),
            Field::Transparency => match self.options.transparency.as_str() {
                "off" => "透明底".into(),
                _ => "白底".into(),
            },
            Field::MonoThreshold => match self.options.mono_threshold.as_str() {
                "fixed" => "固定阈值".into(),
                "adaptive" => "局部阈值".into(),
                _ => "Otsu".into(),
            },
            Field::MonoCutoff => self.options.mono_cutoff.to_string(),
            Field::VcMode => match self.options.vecline_trace.vc_mode.as_str() {
                "auto" => "自动几何".into(),
                "pixel" => "像素矩形".into(),
                "exact" => "精确轮廓".into(),
                _ => "曲线".into(),
            },
            Field::VcPreset => match self.options.vecline_trace.vc_preset.as_str() {
                "logo" => "标志".into(),
                "lineart" => "线稿".into(),
                "poster" => "海报".into(),
                "photo" => "照片".into(),
                "detailed" => "细节".into(),
                "clean" => "清理".into(),
                _ => "默认".into(),
            },
            Field::VcTolerance => trim_number(self.options.vecline_trace.vc_tolerance),
            Field::VcFitError => trim_number(self.options.vecline_trace.vc_fit_error),
            Field::VcOptimizeError => trim_number(self.options.vecline_trace.vc_optimize_error),
            Field::VcMinArea => self.options.vecline_trace.vc_min_area.to_string(),
            Field::VcGradients => on_off(self.options.vecline_trace.vc_gradients),
            Field::LloydIterations => self.options.lloyd_iterations.to_string(),
            Field::FilterOil => filter_value(self.filter(0)),
            Field::FilterOverprint => filter_value(self.filter(1)),
            Field::FilterPixel => filter_value(self.filter(2)),
            Field::FilterAscii => filter_value(self.filter(3)),
            Field::FilterBlueline => filter_value(self.filter(4)),
            Field::FilterGlass => filter_value(self.filter(5)),
            Field::CorrectionPerspective => on_off(self.perspective()),
            Field::CorrectionDewarp => on_off(self.dewarp()),
        }
    }

    pub fn field_enabled(&self, field: Field) -> bool {
        let quantization = self.options.quantization.as_str();
        let tracing = self.options.tracing.as_str();
        let mono = self.options.colors == 1;
        let vc = tracing == "vecline";
        match field {
            Field::VeclineIterations => quantization == "vc" && !mono,
            Field::Despeckle | Field::SmoothCorners | Field::OptimizePaths => !vc,
            Field::Dither => !(mono && quantization == "vc"),
            Field::MonoThreshold | Field::MonoCutoff => mono && quantization == "vc",
            Field::VcMode
            | Field::VcPreset
            | Field::VcTolerance
            | Field::VcFitError
            | Field::VcOptimizeError
            | Field::VcMinArea
            | Field::VcGradients => vc,
            Field::LloydIterations => quantization == "wl",
            Field::CorrectionDewarp => self.perspective(),
            _ => true,
        }
    }

    pub fn reset_field(&mut self, field: Field) {
        match field {
            Field::ExportFormat => self.export.format = "jpeg".into(),
            Field::ExportQuality => self.export.quality = 95,
            Field::ExportScale => self.export.scale = 100.0,
            Field::ExportFilter => self.export.filter = "lanczos3".into(),
            Field::ExportSuffix => self.export.suffix.clear(),
            Field::AutoColor => self.adjust.auto_color = false,
            Field::Grayscale => self.adjust.grayscale = false,
            Field::Blur => self.adjust.blur = 0.0,
            Field::Colors => self.options.colors = 3,
            Field::Prescale => self.options.prescale = 1.0,
            Field::Quantization => self.options.quantization = "mc".into(),
            Field::Dither => self.options.dither = "none".into(),
            Field::Tracing => self.options.tracing = "potrace".into(),
            Field::VeclineIterations => self.options.vecline_iterations = 4,
            Field::Despeckle => self.options.despeckle = 2,
            Field::SmoothCorners => self.options.smooth_corners = 0.0,
            Field::OptimizePaths => self.options.optimize_paths = 5.0,
            Field::Transparency => self.options.transparency = "white".into(),
            Field::MonoThreshold => self.options.mono_threshold = "auto".into(),
            Field::MonoCutoff => self.options.mono_cutoff = 128,
            Field::VcMode => self.options.vecline_trace.vc_mode = "trace".into(),
            Field::VcPreset => self.options.vecline_trace.vc_preset = "default".into(),
            Field::VcTolerance => self.options.vecline_trace.vc_tolerance = 0.4,
            Field::VcFitError => self.options.vecline_trace.vc_fit_error = 0.4,
            Field::VcOptimizeError => self.options.vecline_trace.vc_optimize_error = 0.4,
            Field::VcMinArea => self.options.vecline_trace.vc_min_area = 0,
            Field::VcGradients => self.options.vecline_trace.vc_gradients = false,
            Field::LloydIterations => self.options.lloyd_iterations = 4,
            Field::FilterOil
            | Field::FilterOverprint
            | Field::FilterPixel
            | Field::FilterAscii
            | Field::FilterBlueline
            | Field::FilterGlass => self.set_filter(filter_index(field), 0.0),
            Field::CorrectionPerspective => self.set_correction(|draft| draft.perspective = false),
            Field::CorrectionDewarp => self.set_correction(|draft| draft.dewarp = false),
        }
        self.after_field_change(field);
    }

    /// Step `field` by one notch (wheel or arrow), `direction` ±1.
    pub fn adjust_field(&mut self, field: Field, direction: i32) {
        match field.kind() {
            FieldKind::Select(options) => {
                let current = self.field_select_index(field);
                let next = (current as i32 + direction).rem_euclid(options.len() as i32) as usize;
                self.set_field_select(field, next);
            }
            FieldKind::Toggle => {
                let next = !self.field_bool(field);
                self.set_field_bool(field, next);
            }
            FieldKind::Number => {
                let step = field.step();
                let current = self.field_number(field);
                let mut next = current + step * direction as f64;
                if field == Field::ExportScale {
                    next = (current + direction as f64 * 10.0).clamp(0.0, 100.0);
                }
                if field == Field::Prescale {
                    let step = if current < 1.0 || (current == 1.0 && direction < 0) {
                        0.1
                    } else {
                        0.5
                    };
                    next = current + step * direction as f64;
                    if (current < 1.0 && next > 1.0) || (current > 1.0 && next < 1.0) {
                        next = 1.0;
                    }
                }
                let (min, max) = field.range();
                next = next.clamp(min, max);
                self.set_field_number(field, next);
                self.after_field_change(field);
            }
            FieldKind::Text => {}
        }
    }

    pub fn field_select_index(&self, field: Field) -> usize {
        match field {
            Field::ExportFormat => ["jpeg", "png", "webp"]
                .iter()
                .position(|value| *value == self.export.format)
                .unwrap_or(0),
            Field::ExportFilter => ["lanczos3", "catmullrom", "gaussian", "triangle", "nearest"]
                .iter()
                .position(|value| *value == self.export.filter)
                .unwrap_or(0),
            Field::Quantization => ["mc", "vc", "wl"]
                .iter()
                .position(|value| *value == self.options.quantization)
                .unwrap_or(0),
            Field::Dither => ["none", "floydsteinberg", "riemersma"]
                .iter()
                .position(|value| *value == self.options.dither)
                .unwrap_or(0),
            Field::Tracing => ["potrace", "vecline"]
                .iter()
                .position(|value| *value == self.options.tracing)
                .unwrap_or(0),
            Field::Transparency => ["off", "white"]
                .iter()
                .position(|value| *value == self.options.transparency)
                .unwrap_or(1),
            Field::MonoThreshold => ["auto", "fixed", "adaptive"]
                .iter()
                .position(|value| *value == self.options.mono_threshold)
                .unwrap_or(0),
            Field::VcMode => ["trace", "auto", "pixel", "exact"]
                .iter()
                .position(|value| *value == self.options.vecline_trace.vc_mode)
                .unwrap_or(0),
            Field::VcPreset => [
                "default", "logo", "lineart", "poster", "photo", "detailed", "clean",
            ]
            .iter()
            .position(|value| *value == self.options.vecline_trace.vc_preset)
            .unwrap_or(0),
            _ => 0,
        }
    }

    pub fn set_field_select(&mut self, field: Field, index: usize) {
        match field {
            Field::ExportFormat => self.export.format = ["jpeg", "png", "webp"][index % 3].into(),
            Field::ExportFilter => {
                self.export.filter =
                    ["lanczos3", "catmullrom", "gaussian", "triangle", "nearest"][index % 5].into()
            }
            Field::Quantization => self.options.quantization = ["mc", "vc", "wl"][index % 3].into(),
            Field::Dither => {
                self.options.dither = ["none", "floydsteinberg", "riemersma"][index % 3].into()
            }
            Field::Tracing => self.options.tracing = ["potrace", "vecline"][index % 2].into(),
            Field::Transparency => self.options.transparency = ["off", "white"][index % 2].into(),
            Field::MonoThreshold => {
                self.options.mono_threshold = ["auto", "fixed", "adaptive"][index % 3].into()
            }
            Field::VcMode => {
                self.options.vecline_trace.vc_mode =
                    ["trace", "auto", "pixel", "exact"][index % 4].into()
            }
            Field::VcPreset => {
                self.options.vecline_trace.vc_preset = [
                    "default", "logo", "lineart", "poster", "photo", "detailed", "clean",
                ][index % 7]
                    .into()
            }
            _ => {}
        }
        self.after_field_change(field);
    }

    pub fn set_field_bool(&mut self, field: Field, value: bool) {
        match field {
            Field::AutoColor => self.adjust.auto_color = value,
            Field::Grayscale => self.adjust.grayscale = value,
            Field::CorrectionPerspective => self.set_correction(|draft| draft.perspective = value),
            Field::CorrectionDewarp => self.set_correction(|draft| draft.dewarp = value),
            Field::VcGradients => self.options.vecline_trace.vc_gradients = value,
            _ => {}
        }
        self.after_field_change(field);
    }
}
