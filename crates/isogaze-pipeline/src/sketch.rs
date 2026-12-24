use serde::{Deserialize, Serialize};

#[derive(schemars::JsonSchema, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sketch {
    #[serde(default)]
    pub plane: Plane,
    pub points_mm: Vec<[f64; 2]>,
    pub curves: Vec<Curve>,
    pub constraints: Vec<Constraint>,
    pub operation: Operation,
}

#[derive(schemars::JsonSchema, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Line([usize; 2]),
    Arc([usize; 3]),
    Circle { center: usize, radius_mm: f64 },
}

#[derive(schemars::JsonSchema, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Constraint {
    Fixed(usize),
    Horizontal([usize; 2]),
    Vertical([usize; 2]),
    Coincident([usize; 2]),
    Distance { points: [usize; 2], mm: f64 },
}

#[derive(schemars::JsonSchema, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    ExtrudeMm(f64),
    RevolveDegrees(f64),
    CutMm(f64),
}

#[derive(schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plane {
    #[default]
    Xy,
    Xz,
    Yz,
    Region(String),
}
