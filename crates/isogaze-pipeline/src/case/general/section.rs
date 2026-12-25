use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Section {
    Shell {
        thickness_m: f64,
        offset: f64,
    },
    Membrane {
        thickness_m: f64,
    },
    Beam {
        size_m: [f64; 2],
        direction: [f64; 3],
    },
    Truss {
        area_m2: f64,
    },
}
