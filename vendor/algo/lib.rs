//! Algorithms: colour reduction, tracing, resampling, preview rasterising and
//! the GPU palette kernel. Called by `ops` and `pipeline`, never by the UI.
use chromink_platform::control;
pub mod parallel;
pub use trace::*;

#[cfg(feature = "gpu")]
pub mod gpu;
pub(crate) mod lloyd;
pub(crate) mod matching;
pub mod outline;
pub(crate) mod perceptual;
pub mod quantize;
pub mod raster;
pub mod resample;
pub mod scale;
pub(crate) mod threshold;
pub mod trace;
pub(crate) mod vecline;
pub mod vecline_trace;
