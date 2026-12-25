use isogaze_verify::{Capability, FeaMeshQuality, analysis::MomentBalance};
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
    PrestressedModes(PrestressedModesEvidence),
    Harmonic(HarmonicEvidence),
    Transient(TransientEvidence),
    RandomVibration(RandomVibrationEvidence),
    ResponseSpectrum(ResponseSpectrumEvidence),
    Fatigue(FatigueEvidence),
    Buckling(BucklingEvidence),
    Nonlinear(NonlinearEvidence),
    Thermal(isogaze_verify::analysis::thermal::ThermalEvidence),
    Flow {
        patches: Vec<crate::Patch>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        velocity_change: Option<isogaze_verify::analysis::flow::VelocityChange>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        output_history: BTreeMap<String, Vec<f64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elmer_residual: Option<f64>,
    },
    NaturalConvection {
        heat_imbalance: f64,
        peak_velocity_components_m_s: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        velocity_change: Option<isogaze_verify::analysis::flow::VelocityChange>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        output_history: BTreeMap<String, Vec<f64>>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NonlinearEvidence {
    pub steps: Vec<StepEvidence>,
    #[schemars(with = "Option<serde_json::Value>")]
    pub deformed_mesh: Option<FeaMeshQuality>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepEvidence {
    pub step: String,
    pub increments: u32,
    pub applied_force_n: [f64; 3],
    pub reaction_force_n: [f64; 3],
    pub force_scale_n: f64,
    pub moment_balance: MomentBalance,
    pub maximum_displacement_m: f64,
    pub bend_within_element: f64,
    pub maximum_von_mises_stress_pa: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_plastic_strain: Option<BTreeMap<String, f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembly: Option<isogaze_verify::analysis::contact::AssemblyEvidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HarmonicEvidence {
    pub frequencies_hz: Vec<f64>,
    pub effective_mass_kg: Vec<[f64; 3]>,
    pub moving_mass_kg: [f64; 3],
    pub midside_deviation: Vec<f64>,
    pub sweep_hz: Vec<f64>,
    pub largest_amplitude_m: Vec<f64>,
    pub missing_part_of_response: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BucklingEvidence {
    pub factors: Vec<f64>,
    pub largest_movement_m: f64,
    pub maximum_stress_pa: BTreeMap<String, f64>,
    pub midside_deviation: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FrequencyEvidence {
    pub frequencies_hz: Vec<f64>,
    pub effective_mass_kg: Vec<[f64; 3]>,
    pub moving_mass_kg: [f64; 3],
    pub midside_deviation: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PrestressedModesEvidence {
    pub frequencies_hz: Vec<f64>,
    pub effective_mass_kg: Vec<[f64; 3]>,
    pub moving_mass_kg: [f64; 3],
    pub midside_deviation: Vec<f64>,
    pub preload_net_force_n: f64,
    pub preload_force_scale_n: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operating_speed_hz: Option<f64>,
    #[serde(default)]
    pub is_cyclic_symmetry: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TransientEvidence {
    pub frequencies_hz: Vec<f64>,
    pub time_step_s: f64,
    pub duration_s: f64,
    pub peak_displacement_m: f64,
    pub energy_balance_relative_error: Option<f64>,
    pub is_modal: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RandomVibrationEvidence {
    pub frequencies_hz: Vec<f64>,
    pub effective_mass_kg: Vec<[f64; 3]>,
    pub moving_mass_kg: [f64; 3],
    pub peak_rms_displacement_m: f64,
    pub peak_3sigma_displacement_m: f64,
    pub peak_rms_stress_pa: f64,
    pub peak_3sigma_stress_pa: f64,
    pub min_psd: f64,
    pub max_psd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ResponseSpectrumEvidence {
    pub frequencies_hz: Vec<f64>,
    pub effective_mass_kg: Vec<[f64; 3]>,
    pub moving_mass_kg: [f64; 3],
    pub captured_mass_fraction: f64,
    pub peak_displacement_m: f64,
    pub peak_stress_pa: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FatigueEvidence {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stress_peak: Option<crate::StressPeak>,
    pub min_life_cycles: f64,
    pub median_life_cycles: f64,
    pub max_damage: f64,
    pub min_safety_factor: f64,
    pub critical_point_m: [f64; 3],
    pub critical_stress_pa: f64,
    pub is_singular_corner: bool,
    pub singular_cause: String,
    pub survival_probability: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter_log10_std: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StaticEvidence {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stress_peak: Option<Box<crate::StressPeak>>,
    pub applied_force_n: [f64; 3],
    pub reaction_force_n: [f64; 3],
    pub force_scale_n: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_residual_n: Option<f64>,
    pub moment_balance: MomentBalance,
    pub maximum_displacement_m: f64,
    pub maximum_von_mises_stress_pa: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_above_strength: Option<f64>,
}

impl FatigueEvidence {
    pub(crate) fn unresolved_peak(&self, refined: &Self) -> bool {
        let (Some(base), Some(fine)) = (&self.stress_peak, &refined.stress_peak) else {
            return true;
        };
        base.unresolved_on_refinement(fine)
    }
}
