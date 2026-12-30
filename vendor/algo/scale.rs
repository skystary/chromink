//! General image scaling with a library of separable kernels, run through
//! `fast_image_resize` (runtime SIMD: AVX2/SSE4.1, NEON, SIMD128; identical
//! pixels to its scalar path). Colour is filtered premultiplied by alpha.
//!
//! Tracing keeps its own resampler (`resample`); everything else scales
//! here. Which kernel each feature uses is decided by the caller.
//!
//! Not included: EWA (elliptical, non-separable) kernels and colour-space
//! (linear / Lab) scaling.
use fast_image_resize::{
    images::Image, CpuExtensions, Filter, FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
};
use image::RgbaImage;
use std::f64::consts::{FRAC_2_PI, PI};

/// A scaling kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kernel {
    Nearest,
    /// Box filter whose size adapts to the scale: area averaging.
    Area,
    Bilinear,
    Hamming,
    // Cubic family (Mitchell–Netravali B, C).
    Hermite,
    CatmullRom,
    /// Keys a = −0.75 (OpenCV bicubic).
    Cubic,
    Mitchell,
    BSpline,
    Robidoux,
    RobidouxSharp,
    // Piecewise polynomials.
    Quadric,
    Spline16,
    Spline36,
    Spline64,
    Lagrange2,
    Lagrange3,
    MagicKernel,
    MagicKernelSharp2013,
    MagicKernelSharp2021,
    Gaussian,
    // Windowed sinc.
    Lanczos2,
    Lanczos3,
    Lanczos4,
    Lanczos6,
    Hann,
    HammingSinc,
    Blackman,
    Welch,
    Bartlett,
    BartlettHann,
    Bohman,
    Kaiser,
    Ginseng,
    Sphinx,
    // Jinc-based (separable form).
    Lanczos2Jinc,
    Lanczos3Jinc,
    Lanczos4Jinc,
    Lanczos6Jinc,
}

/// Registry entry: a stable id for settings files and a display name.
pub struct KernelInfo {
    pub kernel: Kernel,
    pub id: &'static str,
    pub name: &'static str,
}

macro_rules! kernels {
    ($($kernel:ident, $id:literal, $name:literal;)*) => {
        /// Every kernel, in menu order.
        pub const KERNELS: &[KernelInfo] = &[
            $(KernelInfo { kernel: Kernel::$kernel, id: $id, name: $name },)*
        ];
    };
}

kernels! {
    Nearest, "nearest", "最近邻";
    Area, "area", "区域平均";
    Bilinear, "triangle", "双线性";
    Hamming, "hamming", "Hamming";
    Hermite, "hermite", "Hermite";
    CatmullRom, "catmullrom", "Catmull-Rom";
    Cubic, "cubic", "Bicubic (a=-0.75)";
    Mitchell, "mitchell", "Mitchell";
    BSpline, "bspline", "B-Spline";
    Robidoux, "robidoux", "Robidoux";
    RobidouxSharp, "robidouxsharp", "Robidoux Sharp";
    Quadric, "quadric", "Quadric";
    Spline16, "spline16", "Spline16";
    Spline36, "spline36", "Spline36";
    Spline64, "spline64", "Spline64";
    Lagrange2, "lagrange2", "Lagrange 2";
    Lagrange3, "lagrange3", "Lagrange 3";
    MagicKernel, "magic", "Magic Kernel";
    MagicKernelSharp2013, "magicsharp2013", "Magic Kernel Sharp 2013";
    MagicKernelSharp2021, "magicsharp2021", "Magic Kernel Sharp 2021";
    Gaussian, "gaussian", "Gaussian";
    Lanczos2, "lanczos2", "Lanczos 2";
    Lanczos3, "lanczos3", "Lanczos 3";
    Lanczos4, "lanczos4", "Lanczos 4";
    Lanczos6, "lanczos6", "Lanczos 6";
    Hann, "hann", "Hann";
    HammingSinc, "hammingsinc", "Hamming Sinc";
    Blackman, "blackman", "Blackman";
    Welch, "welch", "Welch";
    Bartlett, "bartlett", "Bartlett";
    BartlettHann, "bartletthann", "Bartlett-Hann";
    Bohman, "bohman", "Bohman";
    Kaiser, "kaiser", "Kaiser";
    Ginseng, "ginseng", "Ginseng";
    Sphinx, "sphinx", "Sphinx";
    Lanczos2Jinc, "lanczos2jinc", "Lanczos 2 Jinc";
    Lanczos3Jinc, "lanczos3jinc", "Lanczos 3 Jinc";
    Lanczos4Jinc, "lanczos4jinc", "Lanczos 4 Jinc";
    Lanczos6Jinc, "lanczos6jinc", "Lanczos 6 Jinc";
}

impl Kernel {
    pub fn info(self) -> &'static KernelInfo {
        KERNELS
            .iter()
            .find(|info| info.kernel == self)
            .expect("every kernel is registered")
    }

    /// Kernel for a settings id; unknown ids fall back to Lanczos 3.
    pub fn from_id(id: &str) -> Self {
        KERNELS
            .iter()
            .find(|info| info.id == id)
            .map_or(Self::Lanczos3, |info| info.kernel)
    }

    fn algorithm(self) -> ResizeAlg {
        let custom = |name, func: fn(f64) -> f64, support| {
            ResizeAlg::Convolution(FilterType::Custom(
                Filter::new(name, func, support).expect("finite positive support"),
            ))
        };
        match self {
            Self::Nearest => ResizeAlg::Nearest,
            Self::Area => ResizeAlg::Convolution(FilterType::Box),
            Self::Bilinear => ResizeAlg::Convolution(FilterType::Bilinear),
            Self::Hamming => ResizeAlg::Convolution(FilterType::Hamming),
            Self::CatmullRom => ResizeAlg::Convolution(FilterType::CatmullRom),
            Self::Mitchell => ResizeAlg::Convolution(FilterType::Mitchell),
            Self::Gaussian => ResizeAlg::Convolution(FilterType::Gaussian),
            Self::Lanczos3 => ResizeAlg::Convolution(FilterType::Lanczos3),
            Self::Hermite => custom("hermite", hermite, 1.0),
            Self::Cubic => custom("cubic", keys075, 2.0),
            Self::BSpline => custom("bspline", bspline, 2.0),
            Self::Robidoux => custom("robidoux", robidoux, 2.0),
            Self::RobidouxSharp => custom("robidouxsharp", robidoux_sharp, 2.0),
            Self::Quadric => custom("quadric", quadric, 1.5),
            Self::Spline16 => custom("spline16", spline16, 2.0),
            Self::Spline36 => custom("spline36", spline36, 3.0),
            Self::Spline64 => custom("spline64", spline64, 4.0),
            Self::Lagrange2 => custom("lagrange2", lagrange2, 1.5),
            Self::Lagrange3 => custom("lagrange3", lagrange3, 2.0),
            Self::MagicKernel => custom("magic", quadric, 1.5),
            Self::MagicKernelSharp2013 => custom("magicsharp2013", magic_sharp_2013, 2.5),
            Self::MagicKernelSharp2021 => custom("magicsharp2021", magic_sharp_2021, 4.5),
            Self::Lanczos2 => custom("lanczos2", lanczos2, 2.0),
            Self::Lanczos4 => custom("lanczos4", lanczos4, 4.0),
            Self::Lanczos6 => custom("lanczos6", lanczos6, 6.0),
            Self::Hann => custom("hann", hann, 3.0),
            Self::HammingSinc => custom("hammingsinc", hamming_sinc, 3.0),
            Self::Blackman => custom("blackman", blackman, 3.0),
            Self::Welch => custom("welch", welch, 3.0),
            Self::Bartlett => custom("bartlett", bartlett, 3.0),
            Self::BartlettHann => custom("bartletthann", bartlett_hann, 3.0),
            Self::Bohman => custom("bohman", bohman, 3.0),
            Self::Kaiser => custom("kaiser", kaiser, 3.0),
            Self::Ginseng => custom("ginseng", ginseng, 3.0),
            Self::Sphinx => custom("sphinx", sphinx, 3.0),
            Self::Lanczos2Jinc => custom("lanczos2jinc", lanczos2_jinc, JINC_ZEROS[1]),
            Self::Lanczos3Jinc => custom("lanczos3jinc", lanczos3_jinc, JINC_ZEROS[2]),
            Self::Lanczos4Jinc => custom("lanczos4jinc", lanczos4_jinc, JINC_ZEROS[3]),
            Self::Lanczos6Jinc => custom("lanczos6jinc", lanczos6_jinc, JINC_ZEROS[5]),
        }
    }
}

/// Scale `source` to `width` × `height` with `kernel`, using all cores.
pub fn scale(source: &RgbaImage, width: u32, height: u32, kernel: Kernel) -> RgbaImage {
    scale_with(source, width, height, kernel, false)
}

/// `scalar` forces the portable path (to check SIMD against it).
fn scale_with(
    source: &RgbaImage,
    width: u32,
    height: u32,
    kernel: Kernel,
    scalar: bool,
) -> RgbaImage {
    let (width, height) = (width.max(1), height.max(1));
    if source.dimensions() == (width, height) || source.width() == 0 || source.height() == 0 {
        return source.clone();
    }
    // RgbaImage holds whole pixels, so its buffer is a valid U8x4 image.
    let source_image = Image::from_vec_u8(
        source.width(),
        source.height(),
        source.as_raw().clone(),
        PixelType::U8x4,
    )
    .expect("RGBA buffer matches its size");
    let mut target = Image::new(width, height, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(kernel.algorithm())
        .use_alpha(true);
    let mut resizer = Resizer::new();
    if scalar {
        // SAFETY: the scalar path is supported by every CPU.
        unsafe { resizer.set_cpu_extensions(CpuExtensions::None) };
    }
    resizer
        .resize(&source_image, &mut target, &options)
        .expect("same pixel type on both sides");
    RgbaImage::from_raw(width, height, target.into_vec()).expect("buffer matches size")
}

// ---- kernel functions (x is the signed distance in source pixels) ----

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// Mitchell–Netravali cubic with parameters B, C.
fn bc_cubic(x: f64, b: f64, c: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        ((12.0 - 9.0 * b - 6.0 * c) * x * x * x
            + (-18.0 + 12.0 * b + 6.0 * c) * x * x
            + (6.0 - 2.0 * b))
            / 6.0
    } else if x < 2.0 {
        ((-b - 6.0 * c) * x * x * x
            + (6.0 * b + 30.0 * c) * x * x
            + (-12.0 * b - 48.0 * c) * x
            + (8.0 * b + 24.0 * c))
            / 6.0
    } else {
        0.0
    }
}

fn hermite(x: f64) -> f64 {
    bc_cubic(x, 0.0, 0.0)
}
fn keys075(x: f64) -> f64 {
    bc_cubic(x, 0.0, 0.75)
}
fn bspline(x: f64) -> f64 {
    bc_cubic(x, 1.0, 0.0)
}
fn robidoux(x: f64) -> f64 {
    bc_cubic(x, 0.378_215_755_093_998_7, 0.310_892_122_453_000_7)
}
fn robidoux_sharp(x: f64) -> f64 {
    bc_cubic(x, 0.262_014_512_399_014_2, 0.368_992_743_800_492_9)
}

/// Quadratic B-spline; also the original Magic Kernel.
fn quadric(x: f64) -> f64 {
    let x = x.abs();
    if x < 0.5 {
        0.75 - x * x
    } else if x < 1.5 {
        0.5 * (x - 1.5) * (x - 1.5)
    } else {
        0.0
    }
}

fn spline16(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        ((x - 9.0 / 5.0) * x - 1.0 / 5.0) * x + 1.0
    } else if x < 2.0 {
        let t = x - 1.0;
        ((-1.0 / 3.0 * t + 4.0 / 5.0) * t - 7.0 / 15.0) * t
    } else {
        0.0
    }
}

fn spline36(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        ((13.0 / 11.0 * x - 453.0 / 209.0) * x - 3.0 / 209.0) * x + 1.0
    } else if x < 2.0 {
        let t = x - 1.0;
        ((-6.0 / 11.0 * t + 270.0 / 209.0) * t - 156.0 / 209.0) * t
    } else if x < 3.0 {
        let t = x - 2.0;
        ((1.0 / 11.0 * t - 45.0 / 209.0) * t + 26.0 / 209.0) * t
    } else {
        0.0
    }
}

fn spline64(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        ((49.0 / 41.0 * x - 6387.0 / 2911.0) * x - 3.0 / 2911.0) * x + 1.0
    } else if x < 2.0 {
        let t = x - 1.0;
        ((-24.0 / 41.0 * t + 4032.0 / 2911.0) * t - 2328.0 / 2911.0) * t
    } else if x < 3.0 {
        let t = x - 2.0;
        ((6.0 / 41.0 * t - 1008.0 / 2911.0) * t + 582.0 / 2911.0) * t
    } else if x < 4.0 {
        let t = x - 3.0;
        ((-1.0 / 41.0 * t + 168.0 / 2911.0) * t - 97.0 / 2911.0) * t
    } else {
        0.0
    }
}

/// Quadratic Lagrange interpolation through three samples.
fn lagrange2(x: f64) -> f64 {
    let x = x.abs();
    if x < 0.5 {
        1.0 - x * x
    } else if x < 1.5 {
        0.5 * (x - 1.0) * (x - 2.0)
    } else {
        0.0
    }
}

/// Cubic Lagrange interpolation through four samples.
fn lagrange3(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        0.5 * (x * x - 1.0) * (x - 2.0)
    } else if x < 2.0 {
        -(x - 1.0) * (x - 2.0) * (x - 3.0) / 6.0
    } else {
        0.0
    }
}

fn magic_sharp_2013(x: f64) -> f64 {
    let x = x.abs();
    if x < 0.5 {
        17.0 / 16.0 - 7.0 / 4.0 * x * x
    } else if x < 1.5 {
        (1.0 - x) * (7.0 / 4.0 - x)
    } else if x < 2.5 {
        -0.125 * (x - 2.5) * (x - 2.5)
    } else {
        0.0
    }
}

fn magic_sharp_2021(x: f64) -> f64 {
    let x = x.abs();
    if x < 0.5 {
        577.0 / 576.0 - 239.0 / 144.0 * x * x
    } else if x < 1.5 {
        35.0 / 36.0 * (x - 1.0) * (x - 239.0 / 140.0)
    } else if x < 2.5 {
        1.0 / 6.0 * (x - 2.0) * (65.0 / 24.0 - x)
    } else if x < 3.5 {
        1.0 / 36.0 * (x - 3.0) * (x - 15.0 / 4.0)
    } else if x < 4.5 {
        -1.0 / 288.0 * (x - 4.5) * (x - 4.5)
    } else {
        0.0
    }
}

/// Sinc windowed by `window(t)`, t = x / support in [−1, 1].
fn windowed(x: f64, support: f64, window: fn(f64) -> f64) -> f64 {
    if x.abs() >= support {
        0.0
    } else {
        sinc(x) * window(x / support)
    }
}

fn lanczos2(x: f64) -> f64 {
    windowed(x, 2.0, sinc)
}
fn lanczos4(x: f64) -> f64 {
    windowed(x, 4.0, sinc)
}
fn lanczos6(x: f64) -> f64 {
    windowed(x, 6.0, sinc)
}
fn hann(x: f64) -> f64 {
    windowed(x, 3.0, |t| 0.5 + 0.5 * (PI * t).cos())
}
fn hamming_sinc(x: f64) -> f64 {
    windowed(x, 3.0, |t| 0.54 + 0.46 * (PI * t).cos())
}
fn blackman(x: f64) -> f64 {
    windowed(x, 3.0, |t| {
        0.42 + 0.5 * (PI * t).cos() + 0.08 * (2.0 * PI * t).cos()
    })
}
fn welch(x: f64) -> f64 {
    windowed(x, 3.0, |t| 1.0 - t * t)
}
fn bartlett(x: f64) -> f64 {
    windowed(x, 3.0, |t| 1.0 - t.abs())
}
fn bartlett_hann(x: f64) -> f64 {
    windowed(x, 3.0, |t| 0.62 - 0.24 * t.abs() + 0.38 * (PI * t).cos())
}
fn bohman(x: f64) -> f64 {
    windowed(x, 3.0, |t| {
        let t = t.abs();
        (1.0 - t) * (PI * t).cos() + (PI * t).sin() / PI
    })
}
fn kaiser(x: f64) -> f64 {
    const BETA: f64 = 6.33;
    windowed(x, 3.0, |t| {
        bessel_i0(BETA * (1.0 - t * t).max(0.0).sqrt()) / bessel_i0(BETA)
    })
}
/// Sinc windowed by the jinc main lobe.
fn ginseng(x: f64) -> f64 {
    windowed(x, 3.0, |t| jinc(t * JINC_ZEROS[0]))
}
/// Sinc windowed by the spherical Bessel main lobe.
fn sphinx(x: f64) -> f64 {
    windowed(x, 3.0, |t| sphinx_lobe(t * SPHINX_ZERO))
}

/// Zeros of jinc (J1(πx)/(πx) scaled to 1 at 0), in pixels.
const JINC_ZEROS: [f64; 6] = [
    1.219_669_891_266_504_5,
    2.233_130_594_381_528_6,
    3.238_315_484_166_236,
    4.241_062_863_796_07,
    5.242_764_376_870_182,
    6.243_921_689_864_488,
];
/// First zero of the spherical Bessel lobe 3(sin y − y cos y)/y³ over π.
const SPHINX_ZERO: f64 = 1.430_296_653_124_202_7;

/// Jinc normalised to 1 at 0.
fn jinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        2.0 * bessel_j1(PI * x) / (PI * x)
    }
}

fn sphinx_lobe(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let y = PI * x;
        3.0 * (y.sin() - y * y.cos()) / (y * y * y)
    }
}

fn jinc_windowed(x: f64, lobes: usize) -> f64 {
    let support = JINC_ZEROS[lobes - 1];
    if x.abs() >= support {
        0.0
    } else {
        jinc(x) * jinc(x * JINC_ZEROS[0] / support)
    }
}
fn lanczos2_jinc(x: f64) -> f64 {
    jinc_windowed(x, 2)
}
fn lanczos3_jinc(x: f64) -> f64 {
    jinc_windowed(x, 3)
}
fn lanczos4_jinc(x: f64) -> f64 {
    jinc_windowed(x, 4)
}
fn lanczos6_jinc(x: f64) -> f64 {
    jinc_windowed(x, 6)
}

/// Bessel J1 (Numerical Recipes rational approximations).
fn bessel_j1(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 8.0 {
        let y = x * x;
        let a = x
            * (72_362_614_232.0
                + y * (-7_895_059_235.0
                    + y * (242_396_853.1
                        + y * (-2_972_611.439 + y * (15_704.482_60 + y * (-30.160_366_06))))));
        let b = 144_725_228_442.0
            + y * (2_300_535_178.0
                + y * (18_583_304.74 + y * (99_447.433_94 + y * (376.999_139_7 + y))));
        a / b
    } else {
        let z = 8.0 / ax;
        let y = z * z;
        let xx = ax - 2.356_194_491;
        let a = 1.0
            + y * (0.183_105e-2
                + y * (-0.351_639_649_6e-4 + y * (0.245_752_017_3e-5 + y * (-0.240_337_019e-6))));
        let b = 0.046_874_999_95
            + y * (-0.200_269_087_3e-3
                + y * (0.844_919_909_6e-5 + y * (-0.882_289_87e-6 + y * 0.105_787_412e-6)));
        let value = (FRAC_2_PI / ax).sqrt() * (xx.cos() * a - z * xx.sin() * b);
        if x < 0.0 {
            -value
        } else {
            value
        }
    }
}

/// Modified Bessel I0 (power series).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..50 {
        term *= half / k as f64;
        let add = term * term;
        sum += add;
        if add < 1e-16 * sum {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern() -> RgbaImage {
        RgbaImage::from_fn(97, 61, |x, y| {
            image::Rgba([
                (x * 7 % 256) as u8,
                (y * 11 % 256) as u8,
                ((x + y) * 5 % 256) as u8,
                if (x / 9 + y / 7) % 3 == 0 {
                    0
                } else {
                    (x * 3 % 256) as u8
                },
            ])
        })
    }

    #[test]
    fn every_kernel_is_registered_once_and_interpolates() {
        let mut ids = std::collections::HashSet::new();
        let color = [120, 60, 200, 255];
        let flat = RgbaImage::from_pixel(40, 30, image::Rgba(color));
        for info in KERNELS {
            assert!(ids.insert(info.id), "duplicate kernel: {}", info.id);
            assert_eq!(Kernel::from_id(info.id), info.kernel);
            for (w, h) in [(13, 9), (97, 71)] {
                let output = scale(&flat, w, h, info.kernel);
                assert_eq!(output.dimensions(), (w, h));
                for pixel in output.pixels() {
                    assert!(
                        pixel
                            .0
                            .into_iter()
                            .zip(color)
                            .all(|(a, b)| a.abs_diff(b) <= 1),
                        "{} {w}x{h}: {pixel:?}",
                        info.id
                    );
                }
            }
        }
    }

    #[test]
    fn simd_and_scalar_paths_give_identical_pixels() {
        let source = pattern();
        for info in KERNELS {
            for (w, h) in [(31, 20), (211, 140)] {
                assert_eq!(
                    scale(&source, w, h, info.kernel),
                    scale_with(&source, w, h, info.kernel, true),
                    "{} {w}x{h}",
                    info.id
                );
            }
        }
    }

    #[test]
    fn transparent_pixels_do_not_stain_neighbours() {
        let source = RgbaImage::from_fn(8, 1, |x, _| {
            if x < 4 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 255, 0, 0])
            }
        });
        for kernel in [Kernel::Area, Kernel::Bilinear, Kernel::Spline36] {
            let small = scale(&source, 3, 1, kernel);
            for pixel in small.pixels().filter(|pixel| pixel[3] > 0) {
                assert!(pixel[1] < 2, "{kernel:?} {pixel:?}");
            }
        }
    }
}
