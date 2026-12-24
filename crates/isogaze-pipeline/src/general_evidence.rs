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
    Frequency(FrequencyEvidence),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FrequencyEvidence {
    pub frequencies_hz: Vec<f64>,
    pub effective_mass_kg: Vec<[f64; 3]>,
    pub moving_mass_kg: [f64; 3],
    pub midside_deviation: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StaticEvidence {
    pub applied_force_n: [f64; 3],
    pub reaction_force_n: [f64; 3],
    pub force_scale_n: f64,
    pub maximum_displacement_m: f64,
    pub maximum_von_mises_stress_pa: f64,
}
