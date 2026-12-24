use isogaze_verify::Capability;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GeneralEvidence {
    pub capability: Capability,
    pub outputs: BTreeMap<String, OutputValue>,
    #[serde(flatten)]
    pub details: AnalysisEvidence,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct OutputValue {
    pub unit: String,
    pub value: f64,
    pub relative_accuracy: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "analysis", rename_all = "snake_case")]
pub enum AnalysisEvidence {
    Static(StaticEvidence),
    Thermal(isogaze_verify::analysis::thermal::ThermalEvidence),
    Flow {
        patches: Vec<crate::Patch>,
    },
    NaturalConvection {
        heat_imbalance: f64,
        peak_velocity_components_m_s: [f64; 3],
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StaticEvidence {
    pub applied_force_n: [f64; 3],
    pub reaction_force_n: [f64; 3],
    pub force_scale_n: f64,
    pub maximum_displacement_m: f64,
    pub maximum_von_mises_stress_pa: f64,
}
