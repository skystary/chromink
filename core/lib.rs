//! The middle layer between the codecs and the front end: scheduling, state,
//! documents, operations, algorithms and the preview pipeline. The UI talks
//! only to this crate; codecs are reached through it.
pub use chromink_algo as algo;
pub mod config;
pub use chromink_platform::control;
pub mod controller;
pub mod document;
pub mod engine;
pub mod export;
pub mod file_state;
pub mod layout;
pub mod library;
pub mod marks;
pub mod mode;
pub mod ops;
pub use algo::parallel;
pub mod params;
pub mod pipeline;
pub mod storage;
pub mod tools;

pub use chromink_codec as codec;
pub use chromink_platform::local_time;

pub use algo::{raster, scale, trace::*, vecline_trace};
pub use chromink_platform::limits::MAX_PIXELS;

#[cfg(test)]
mod tests;
