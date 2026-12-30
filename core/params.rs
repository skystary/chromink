//! Declarative metadata for every parameter: names, kinds, ranges, steps
//! and option lists. The front end builds its buttons from these.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Field {
    ExportFormat,
    ExportQuality,
    ExportScale,
    ExportFilter,
    ExportSuffix,
    AutoColor,
    Grayscale,
    Blur,
    Colors,
    Prescale,
    Quantization,
    Dither,
    Tracing,
    VeclineIterations,
    Despeckle,
    SmoothCorners,
    OptimizePaths,
    Transparency,
    MonoThreshold,
    MonoCutoff,
    VcMode,
    VcPreset,
    VcTolerance,
    VcFitError,
    VcOptimizeError,
    VcMinArea,
    VcGradients,
    LloydIterations,
    FilterOil,
    FilterOverprint,
    FilterPixel,
    FilterAscii,
    FilterBlueline,
    FilterGlass,
    CorrectionPerspective,
    CorrectionDewarp,
}

#[derive(Clone, Copy)]
pub enum FieldKind {
    Number,
    Text,
    Toggle,
    Select(&'static [(&'static str, &'static str)]),
}

const FORMATS: &[(&str, &str)] = &[("jpeg", "JPEG"), ("png", "PNG"), ("webp", "WebP")];
const FILTERS: &[(&str, &str)] = &[
    ("lanczos3", "Lanczos3"),
    ("catmullrom", "CatmullRom"),
    ("gaussian", "Gaussian"),
    ("triangle", "Triangle"),
    ("nearest", "Nearest"),
];
const QUANTIZERS: &[(&str, &str)] = &[
    ("mc", "Median cut"),
    ("vc", "Vecline Lloyd"),
    ("wl", "Oklab Wu + Lloyd"),
];
const DITHERS: &[(&str, &str)] = &[
    ("none", "关闭"),
    ("floydsteinberg", "Floyd–Steinberg"),
    ("riemersma", "Riemersma"),
];
const TRACERS: &[(&str, &str)] = &[("potrace", "Potrace"), ("vecline", "Vecline")];
const TRANSPARENCY: &[(&str, &str)] = &[("off", "透明底"), ("white", "白底")];
const MONO_THRESHOLD: &[(&str, &str)] = &[
    ("auto", "Otsu 自动阈值"),
    ("fixed", "固定亮度阈值"),
    ("adaptive", "Bradley 局部阈值"),
];
const VC_MODES: &[(&str, &str)] = &[
    ("trace", "曲线描摹"),
    ("auto", "自动几何"),
    ("pixel", "像素矩形"),
    ("exact", "精确轮廓"),
];
const VC_PRESETS: &[(&str, &str)] = &[
    ("default", "默认"),
    ("logo", "标志"),
    ("lineart", "线稿"),
    ("poster", "海报"),
    ("photo", "照片"),
    ("detailed", "细节"),
    ("clean", "清理"),
];

/// Stable field order used by native control tags.
pub const ALL_FIELDS: &[Field] = &[
    Field::ExportFormat,
    Field::ExportQuality,
    Field::ExportScale,
    Field::ExportFilter,
    Field::ExportSuffix,
    Field::AutoColor,
    Field::Grayscale,
    Field::Blur,
    Field::Colors,
    Field::Prescale,
    Field::Quantization,
    Field::Dither,
    Field::Tracing,
    Field::VeclineIterations,
    Field::Despeckle,
    Field::SmoothCorners,
    Field::OptimizePaths,
    Field::Transparency,
    Field::MonoThreshold,
    Field::MonoCutoff,
    Field::VcMode,
    Field::VcPreset,
    Field::VcTolerance,
    Field::VcFitError,
    Field::VcOptimizeError,
    Field::VcMinArea,
    Field::VcGradients,
    Field::LloydIterations,
    Field::FilterOil,
    Field::FilterOverprint,
    Field::FilterPixel,
    Field::FilterAscii,
    Field::FilterBlueline,
    Field::FilterGlass,
    Field::CorrectionPerspective,
    Field::CorrectionDewarp,
];

pub const FLAT_FIELDS: &[Field] = &[
    Field::ExportFormat,
    Field::ExportQuality,
    Field::ExportScale,
    Field::ExportFilter,
    Field::AutoColor,
    Field::Grayscale,
    Field::Blur,
    Field::ExportSuffix,
];

pub const EDIT_FIELDS: &[Field] = &[
    Field::Colors,
    Field::Prescale,
    Field::Quantization,
    Field::Dither,
    Field::Tracing,
    Field::VeclineIterations,
    Field::Despeckle,
    Field::SmoothCorners,
    Field::OptimizePaths,
    Field::Transparency,
    Field::MonoThreshold,
    Field::MonoCutoff,
    Field::VcMode,
    Field::VcPreset,
    Field::VcTolerance,
    Field::VcFitError,
    Field::VcOptimizeError,
    Field::VcMinArea,
    Field::VcGradients,
    Field::LloydIterations,
];

pub const FILTER_FIELDS: &[Field] = &[
    Field::FilterOil,
    Field::FilterOverprint,
    Field::FilterPixel,
    Field::FilterAscii,
    Field::FilterBlueline,
    Field::FilterGlass,
];

impl Field {
    pub fn index(self) -> usize {
        ALL_FIELDS
            .iter()
            .position(|field| *field == self)
            .unwrap_or(0)
    }

    pub fn from_index(index: usize) -> Option<Self> {
        ALL_FIELDS.get(index).copied()
    }

    pub fn kind(self) -> FieldKind {
        match self {
            Field::ExportFormat => FieldKind::Select(FORMATS),
            Field::ExportQuality
            | Field::ExportScale
            | Field::Blur
            | Field::Colors
            | Field::Prescale
            | Field::VeclineIterations
            | Field::Despeckle
            | Field::SmoothCorners
            | Field::OptimizePaths
            | Field::MonoCutoff
            | Field::VcTolerance
            | Field::VcFitError
            | Field::VcOptimizeError
            | Field::VcMinArea
            | Field::LloydIterations
            | Field::FilterOil
            | Field::FilterOverprint
            | Field::FilterPixel
            | Field::FilterAscii
            | Field::FilterBlueline
            | Field::FilterGlass => FieldKind::Number,
            Field::ExportFilter => FieldKind::Select(FILTERS),
            Field::ExportSuffix => FieldKind::Text,
            Field::AutoColor | Field::Grayscale => FieldKind::Toggle,
            Field::Quantization => FieldKind::Select(QUANTIZERS),
            Field::Dither => FieldKind::Select(DITHERS),
            Field::Tracing => FieldKind::Select(TRACERS),
            Field::Transparency => FieldKind::Select(TRANSPARENCY),
            Field::MonoThreshold => FieldKind::Select(MONO_THRESHOLD),
            Field::VcMode => FieldKind::Select(VC_MODES),
            Field::VcPreset => FieldKind::Select(VC_PRESETS),
            Field::VcGradients => FieldKind::Toggle,
            Field::CorrectionPerspective | Field::CorrectionDewarp => FieldKind::Toggle,
        }
    }

    pub fn range(self) -> (f64, f64) {
        match self {
            Field::ExportQuality => (1.0, 100.0),
            Field::ExportScale => (0.0, 2000.0),
            Field::Blur => (0.0, 10.0),
            Field::Colors => (1.0, 32.0),
            Field::Prescale => (0.5, 8.0),
            Field::VeclineIterations => (0.0, 32.0),
            Field::Despeckle => (0.0, 1000.0),
            Field::SmoothCorners => (0.0, 1.3),
            Field::OptimizePaths => (0.0, 5.0),
            Field::MonoCutoff => (0.0, 255.0),
            Field::VcTolerance | Field::VcFitError | Field::VcOptimizeError => (0.0, 10.0),
            Field::VcMinArea => (0.0, 100000.0),
            Field::LloydIterations => (0.0, 32.0),
            Field::FilterOil | Field::FilterBlueline => (0.0, 100.0),
            Field::FilterOverprint => (0.0, 12.0),
            Field::FilterPixel => (0.0, 40.0),
            Field::FilterAscii | Field::FilterGlass => (0.0, 500.0),
            _ => (0.0, 0.0),
        }
    }

    pub fn step(self) -> f64 {
        match self {
            Field::Colors
            | Field::ExportQuality
            | Field::VeclineIterations
            | Field::Despeckle
            | Field::MonoCutoff
            | Field::VcMinArea
            | Field::LloydIterations
            | Field::FilterOverprint
            | Field::FilterPixel
            | Field::FilterOil
            | Field::FilterBlueline => 1.0,
            Field::ExportScale => 10.0,
            Field::Prescale => 0.5,
            Field::SmoothCorners
            | Field::VcTolerance
            | Field::VcFitError
            | Field::VcOptimizeError => 0.05,
            Field::OptimizePaths => 0.5,
            Field::Blur => 0.2,
            Field::FilterAscii | Field::FilterGlass => 10.0,
            _ => 1.0,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Field::ExportFormat => "格式",
            Field::ExportQuality => "质量",
            Field::ExportScale => "缩放",
            Field::ExportFilter => "算法",
            Field::ExportSuffix => "后缀",
            Field::AutoColor => "色彩",
            Field::Grayscale => "灰度",
            Field::Blur => "模糊",
            Field::Colors => "色数",
            Field::Prescale => "精度",
            Field::Quantization => "减色",
            Field::Dither => "拟色",
            Field::Tracing => "描摹",
            Field::VeclineIterations => "精修",
            Field::Despeckle => "斑点",
            Field::SmoothCorners => "转角",
            Field::OptimizePaths => "优化",
            Field::Transparency => "白底",
            Field::MonoThreshold => "单色阈值",
            Field::MonoCutoff => "截止",
            Field::VcMode => "几何",
            Field::VcPreset => "预设",
            Field::VcTolerance => "容差",
            Field::VcFitError => "拟合",
            Field::VcOptimizeError => "合并",
            Field::VcMinArea => "小面积",
            Field::VcGradients => "渐变",
            Field::LloydIterations => "Lloyd",
            Field::FilterOil => "油画",
            Field::FilterOverprint => "套印",
            Field::FilterPixel => "像素",
            Field::FilterAscii => "ASCII",
            Field::FilterBlueline => "蓝线白描",
            Field::FilterGlass => "拼贴彩窗",
            Field::CorrectionPerspective => "透视",
            Field::CorrectionDewarp => "展平",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Field::ExportFormat => "导出格式",
            Field::ExportQuality => "JPEG 质量",
            Field::ExportScale => "最短边缩放",
            Field::ExportFilter => "缩放算法",
            Field::ExportSuffix => "后缀",
            Field::AutoColor => "自动色彩",
            Field::Grayscale => "灰度",
            Field::Blur => "模糊",
            Field::Colors => "色数",
            Field::Prescale => "描摹精度",
            Field::Quantization => "减色算法",
            Field::Dither => "拟色",
            Field::Tracing => "描摹方式",
            Field::VeclineIterations => "精修次数",
            Field::Despeckle => "斑点过滤",
            Field::SmoothCorners => "转角平滑",
            Field::OptimizePaths => "路径优化",
            Field::Transparency => "描摹结果白底预览",
            Field::MonoThreshold => "单色阈值",
            Field::MonoCutoff => "单色截止亮度",
            Field::VcMode => "几何模式",
            Field::VcPreset => "图像预设",
            Field::VcTolerance => "轮廓简化容差",
            Field::VcFitError => "曲线拟合误差",
            Field::VcOptimizeError => "曲线合并误差",
            Field::VcMinArea => "小区域面积",
            Field::VcGradients => "渐变重建",
            Field::LloydIterations => "Lloyd 迭代次数",
            Field::FilterOil => "油画",
            Field::FilterOverprint => "套印",
            Field::FilterPixel => "像素",
            Field::FilterAscii => "ASCII",
            Field::FilterBlueline => "蓝线白描",
            Field::FilterGlass => "拼贴彩窗",
            Field::CorrectionPerspective => "透视校正",
            Field::CorrectionDewarp => "页面展平",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Field::ExportFormat => "压缩导出的输出格式。JPEG 使用质量参数，PNG 与 WebP 为无损编码。",
            Field::ExportQuality => "JPEG 质量 1–100。数值越高文件通常越大；PNG 和 WebP 不使用此值。",
            Field::ExportScale => "按最短边等比缩放。0 关闭缩放；滚轮每格 10%，最大 100%；手动输入可超过 100% 或输入像素。",
            Field::ExportFilter => "缩放采样算法。Lanczos3 最锐利但稍慢，Nearest 最快且保留硬边。",
            Field::ExportSuffix => "输出文件名后缀，默认为空。经过校正的图片自动使用 cor（文件名 _cor）；可手动改写。留空且格式与原图一致时直接覆盖原图。",
            Field::AutoColor => "一键分析白平衡、色阶和中间调；无随机成分，同一图像结果固定。",
            Field::Grayscale => "将当前预览、导出和打印转换为灰度。",
            Field::Blur => "高斯模糊半径 0–10px，步进 0.2px；滚轮按步进调整。",
            Field::Colors => "描摹使用的颜色数量，1–32。1 是单色，透明区域为背景；2–32 为彩色。颜色越多通常越慢、SVG 越大。",
            Field::Prescale => "在描摹之前缩放输入位图，最低 0.5；1 表示不变，低于 1 每档 0.1，1 及以上每档 0.5。放大可能保留细线，缩小可减少噪点和计算量。",
            Field::Quantization => "Median cut 保持原方案；Vecline Lloyd 使用 RGB Wu 初始化及分桶 Oklab 精修；Oklab Wu + Lloyd 使用 Oklab Wu 初始化及完整颜色加权迭代。",
            Field::Dither => "用误差扩散模拟减色后丢失的颜色层次。关闭更适合字帖和清晰轮廓；Floyd–Steinberg 按行扩散误差；Riemersma 沿连续曲线扩散。",
            Field::Tracing => "选择边界算法。Potrace 逐色二值化并叠加；Vecline 提取彩色连通区域，拟合共享或独立边界，可重建渐变。",
            Field::VeclineIterations => "Vecline 平均色的分桶 Lloyd 迭代次数，0–32；0 跳过。",
            Field::Despeckle => "删除面积不超过此像素数的斑点和小孔。0 保留全部；数值过大可能删除标点或细节。",
            Field::SmoothCorners => "决定哪些转角保留为尖角、哪些拟合为平滑曲线。0 全部保留为角点；数值增大更圆滑，最多 1.3。",
            Field::OptimizePaths => "相邻平滑贝塞尔曲线的合并误差容限，单位为描摹内部位图的像素。默认 5，每档 0.5；0 跳过合并。",
            Field::Transparency => "只为描摹结果的透明和半透明区域添加白色预览衬底。关闭时显示棋盘格；开启时显示白底。",
            Field::MonoThreshold => "Vecline 单色使用官方阈值流程。Otsu 根据亮度直方图选阈值；固定模式指定截止值；Bradley 根据邻域均值识别笔画。",
            Field::MonoCutoff => "固定阈值，Rec.709 亮度不超过此值为黑色。透明像素不参与。",
            Field::VcMode => "曲线模式拟合贝塞尔；像素模式合并同色矩形；精确模式保留减色后的像素边界；自动按原图颜色与行密度选择。",
            Field::VcPreset => "采用 Vecline 官方预设的描摹和预处理参数；保留独立的色数及减色算法。",
            Field::VcTolerance => "Douglas–Peucker 简化距离，内部位图像素单位；0 不进行距离简化。",
            Field::VcFitError => "Schneider 贝塞尔拟合的像素误差预算。较大值减少曲线段。",
            Field::VcOptimizeError => "相邻曲线合并允许的像素偏差。与拟合误差相互独立，过大可能改变细节。",
            Field::VcMinArea => "Vecline 按最长公共边吸收面积小于此值的连通区域；0 保留全部。",
            Field::VcGradients => "先连接相邻的近色带，再拟合线性／径向渐变。只有实测误差低于平涂方案时采用。",
            Field::LloydIterations => "Oklab Wu 初始化后，对完整颜色分布进行加权 Lloyd 聚类。0 仅使用 Oklab Wu；最多 32 轮。",
            Field::FilterOil => "油画细节 0–100；0 关闭，越大保留越多细节。滚轮调整，点击输入，双击归零。",
            Field::FilterOverprint => "套印色数 0–12；0 关闭，越大使用越多印刷色阶。",
            Field::FilterPixel => "像素细节 0–40；0 关闭，越大像素块越小。",
            Field::FilterAscii => "ASCII 细节 0–500，步进 10；0 关闭，越大字符越密。",
            Field::FilterBlueline => "白描细节 0–100；0 关闭，越大保留越多边缘。",
            Field::FilterGlass => "彩窗细节 0–500，步进 10；0 关闭，越大玻璃块越细。",
            Field::CorrectionPerspective => "自动检测四个角；也可关闭后点击四角再打开。",
            Field::CorrectionDewarp => "按透视校正后的边缘弯曲展平；需要先开启透视校正。",
        }
    }

    pub fn options(self) -> Option<&'static [(&'static str, &'static str)]> {
        match self.kind() {
            FieldKind::Select(options) => Some(options),
            _ => None,
        }
    }
}

pub fn filter_on_value(index: usize) -> f64 {
    [60.0, 4.0, 15.0, 120.0, 60.0, 120.0][index]
}

/// Index of a filter field into `tools::FILTER_IDS`.
pub fn filter_index(field: Field) -> usize {
    match field {
        Field::FilterOil => 0,
        Field::FilterOverprint => 1,
        Field::FilterPixel => 2,
        Field::FilterAscii => 3,
        Field::FilterBlueline => 4,
        _ => 5,
    }
}

/// A number without trailing zeros (at most two decimals).
pub fn trim_number(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 {
        format!("{}", value.round() as i64)
    } else {
        let text = format!("{value:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
