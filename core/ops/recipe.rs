use serde::{Deserialize, Serialize};

/// An ordered edit recipe. Each step is replayed against the source, so crops
/// and rotations can be applied repeatedly without losing earlier geometry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EditDocument {
    pub steps: Vec<EditOp>,
    pub auto_color: bool,
    pub grayscale: bool,
    pub blur: f32,
    pub filters: Vec<FilterSpec>,
}

impl EditDocument {
    /// The same edits for a copy of the source scaled by `factor`: crops
    /// are stored in source pixels, corners are already relative.
    pub fn scaled(&self, factor: f64) -> Self {
        let mut scaled = self.clone();
        for step in &mut scaled.steps {
            if let EditOp::Crop {
                x,
                y,
                width,
                height,
            } = step
            {
                *x *= factor;
                *y *= factor;
                *width *= factor;
                *height *= factor;
            }
        }
        scaled
    }

    /// Only crops and rotations: nothing that changes colour or warps.
    pub fn geometry_only(&self) -> bool {
        self.steps
            .iter()
            .all(|step| matches!(step, EditOp::Crop { .. } | EditOp::Rotate { .. }))
            && !self.auto_color
            && !self.grayscale
            && self.blur <= 0.01
            && self.filters.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EditOp {
    Correction {
        corners: Vec<[f64; 2]>,
        perspective: bool,
        dewarp: bool,
        #[serde(default)]
        refine: Vec<[f64; 2]>,
    },
    Crop {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    Rotate {
        degrees: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterSpec {
    pub name: String,
    pub parameter: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CorrectionSpec {
    pub corners: Vec<[f64; 2]>,
    pub perspective: bool,
    pub dewarp: bool,
    pub refine: Vec<[f64; 2]>,
}
