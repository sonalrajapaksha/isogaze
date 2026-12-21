mod convergence;

mod inputs;

pub use convergence::{CfdConvergence, FeaConvergence, cfd_convergence, fea_convergence};

pub use inputs::*;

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
