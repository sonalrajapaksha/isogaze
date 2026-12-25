mod accuracy;
pub mod analysis;
mod boundary;

mod bounds;
mod capability;
mod capability_evidence;
mod conservation;

mod convergence;
pub mod hand_calc;

mod inputs;
mod mesh;
mod reference;
mod report;

pub use accuracy::{
    BeamAccuracyInputs, FlowAccuracyInputs, FlowElement, FlowPattern, SHOWN_BEAM_ACCURACY,
    SHOWN_FLOW_ACCURACY, ShownBeamAccuracy, ShownFlowAccuracy, cfd_accuracy_definition,
    cfd_accuracy_range, fea_accuracy_definition, fea_accuracy_range,
};
pub use boundary::{
    cfd_boundary_consistency, cfd_boundary_definition, fea_boundary_consistency,
    fea_boundary_definition,
};

pub use bounds::{CfdBounds, FeaBounds, cfd_bounds, fea_bounds};
pub use capability::Capability;
pub use capability_evidence::*;
pub use conservation::{
    ForceBalanceTolerance, MassBalanceTolerance, cfd_conservation, fea_conservation,
};

pub use convergence::{CfdConvergence, FeaConvergence, cfd_convergence, fea_convergence};

pub use inputs::*;
pub use mesh::{CfdMeshLimits, FeaMeshLimits, MeshFailure, cfd_mesh_quality, fea_mesh_quality};
pub use reference::{ReferenceTolerance, cfd_reference_comparison, fea_reference_comparison};

pub use report::{
    CfdThresholds, Coverage, EvidenceSeries, FeaThresholds, MeshQualityOverride, ReportCheck,
    ReportError, ResultIdentity, SolverProvenance, VerificationReport, VerificationRequest,
    VerificationThresholds,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ResultKind {
    SimpleFoamLaminarDuct,
    CalculixLinearCantilever,
    #[serde(untagged)]
    Analysis(Capability),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckDefinition<T> {
    pub id: &'static str,
    pub version: u32,
    pub applies_to: ResultKind,
    pub method: &'static str,
    pub thresholds: T,
}

impl<T> CheckDefinition<T> {
    pub fn applies_to(&self, kind: ResultKind) -> bool {
        self.applies_to == kind
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    NotApplicable,
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckOutcome {
    pub verdict: Verdict,
    pub reason: String,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Evidence {
    pub quantity: String,
    pub unit: String,
    pub value: Option<f64>,
}

fn check_outcome(pass: bool, passed: &str, failed: &str, evidence: Vec<Evidence>) -> CheckOutcome {
    let (verdict, reason) = if pass {
        (Verdict::Pass, passed)
    } else {
        (Verdict::Fail, failed)
    };
    CheckOutcome {
        verdict,
        reason: reason.into(),
        evidence,
    }
}

fn unsupported_result() -> CheckOutcome {
    CheckOutcome {
        verdict: Verdict::NotApplicable,
        reason: "The check does not apply to this result kind.".into(),
        evidence: Vec::new(),
    }
}

fn measurement(quantity: &str, unit: &str, value: f64) -> Evidence {
    Evidence {
        quantity: quantity.into(),
        unit: unit.into(),
        value: value.is_finite().then_some(value),
    }
}

fn within_limit(value: Option<f64>, limit: f64) -> bool {
    limit.is_finite() && limit >= 0.0 && value.is_some_and(|value| value <= limit)
}

fn resultant([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}

fn within_tolerance(error: f64, scale: f64, absolute: f64, relative: f64) -> bool {
    let limit = absolute + relative * scale;
    absolute >= 0.0
        && relative >= 0.0
        && scale.is_finite()
        && error.is_finite()
        && limit.is_finite()
        && error <= limit
}
