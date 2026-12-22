use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{BeamAccuracyInputs, FlowAccuracyInputs, ResultKind};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum VerificationInputs {
    SimpleFoamLaminarDuct(CfdInputs),
    CalculixLinearCantilever(FeaInputs),
}

impl VerificationInputs {
    pub fn kind(&self) -> ResultKind {
        match self {
            Self::SimpleFoamLaminarDuct(_) => ResultKind::SimpleFoamLaminarDuct,
            Self::CalculixLinearCantilever(_) => ResultKind::CalculixLinearCantilever,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CfdInputs {
    pub residual_history: BTreeMap<String, Vec<f64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exempt_residuals: BTreeMap<String, String>,
    pub monitor_history: BTreeMap<String, Vec<f64>>,
    pub mesh: Option<CfdMeshQuality>,
    pub patch_fluxes: Vec<PatchFlux>,
    pub expected_patches: Vec<PatchCondition>,
    pub fields: Vec<ResultField>,
    pub reference: Option<ReferenceComparison>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_quantity: Option<CfdReferenceQuantity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_section: Option<ReferenceSection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<FlowAccuracyInputs>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReferenceSection {
    pub declared_area_m2: f64,
    pub inlet_area_m2: f64,
    pub outlet_area_m2: f64,
    pub allowed_inlet_difference_m2: f64,
    pub allowed_outlet_difference_m2: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeaInputs {
    pub solver: SolverLogSummary,
    pub equilibrium_residual: Option<EquilibriumResidual>,
    pub mesh: Option<FeaMeshQuality>,
    pub reactions: Vec<NodalForce>,
    pub applied_loads: Vec<NodalForce>,
    pub load_regions: Vec<RegionCoverage>,
    pub constraint_regions: Vec<RegionCoverage>,
    pub rigid_body_modes_constrained: Option<bool>,
    pub beam_length_m: f64,
    pub fields: Vec<ResultField>,
    pub reference: Option<ReferenceComparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_beam: Option<ReferenceBeam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<BeamAccuracyInputs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_stress_pa: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReferenceBeam {
    pub length_m: f64,
    pub width_m: f64,
    pub height_m: f64,
    pub poisson_ratio: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolverLogSummary {
    pub converged: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EquilibriumResidual {
    pub norm_n: f64,
    pub maximum_n: f64,
    pub output_rounding_norm_n: f64,
    pub free_degrees_of_freedom: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CfdMeshQuality {
    pub minimum_volume_m3: f64,
    pub maximum_non_orthogonality_deg: f64,
    pub maximum_skewness: f64,
    pub maximum_aspect_ratio: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centres_behind_boundary: Option<CentresBehindBoundary>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CentresBehindBoundary {
    pub faces: usize,
    pub deepest_in_cell_sizes: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FeaMeshQuality {
    pub minimum_scaled_jacobian: f64,
    pub maximum_aspect_ratio: f64,
    pub maximum_distortion: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchFlux {
    pub patch: PatchCondition,
    pub outward_mass_flow_kg_s: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchCondition {
    pub name: String,
    pub conditions: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NodalForce {
    pub node_id: u64,
    pub position_m: [f64; 3],
    pub force_n: [f64; 3],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionCoverage {
    pub name: String,
    pub node_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultField {
    pub quantity: FieldQuantity,
    pub association: FieldAssociation,
    pub unit: String,
    pub components: usize,
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldQuantity {
    AbsolutePressure,
    Temperature,
    Velocity,
    Displacement,
    Stress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldAssociation {
    Point,
    Cell,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReferenceComparison {
    pub measured: f64,
    pub expected: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CfdReferenceQuantity {
    VolumeFlow,
    PressureDrop,
}
