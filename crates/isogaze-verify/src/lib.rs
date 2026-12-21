mod boundary;

mod bounds;
mod conservation;

mod convergence;

mod inputs;
mod mesh;

pub use boundary::{
    cfd_boundary_consistency, cfd_boundary_definition, fea_boundary_consistency,
    fea_boundary_definition,
};

pub use bounds::{CfdBounds, FeaBounds, cfd_bounds, fea_bounds};
pub use conservation::{BalanceTolerance, cfd_conservation, fea_conservation};

pub use convergence::{CfdConvergence, FeaConvergence, cfd_convergence, fea_convergence};

pub use inputs::*;
pub use mesh::{CfdMeshLimits, FeaMeshLimits, cfd_mesh_quality, fea_mesh_quality};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResultKind {
    SimpleFoamLaminarDuct,
    CalculixLinearCantilever,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    NotApplicable,
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckOutcome {
    pub verdict: Verdict,
    pub reason: String,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
