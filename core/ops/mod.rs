//! Deterministic operations on an image. A recipe of operations is replayed
//! by `ops::pipeline::render`, so preview, export and print share one result.
pub mod adjust;
pub mod correction;
pub mod crop;
pub mod filters;
pub mod history;
pub mod pipeline;
pub mod recipe;

pub use history::{EditState, History};
pub use recipe::{CorrectionSpec, EditDocument, EditOp, FilterSpec};
