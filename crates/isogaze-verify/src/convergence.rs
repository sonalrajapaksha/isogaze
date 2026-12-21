use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{CheckDefinition, CheckOutcome, Evidence, ResultKind, Verdict, VerificationInputs};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CfdConvergence {
    pub final_residual_max: BTreeMap<String, f64>,
    pub monitor_relative_span_max: BTreeMap<String, f64>,
    pub monitor_window: usize,
}

impl CfdConvergence {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "cfd.residuals",
            version: 1,
            applies_to: ResultKind::SimpleFoamLaminarDuct,
            method: "Check final equation residuals and monitor relative spans over the trailing iteration window.",
            thresholds: self,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FeaConvergence {
    pub residual_force_max_n: f64,
}

impl FeaConvergence {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "fea.convergence",
            version: 1,
            applies_to: ResultKind::CalculixLinearCantilever,
            method: "Require a converged solver status and check the final residual force norm.",
            thresholds: self,
        }
    }
}

pub fn cfd_convergence(inputs: &VerificationInputs, limits: &CfdConvergence) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };

    let mut pass = !limits.final_residual_max.is_empty()
        && !limits.monitor_relative_span_max.is_empty()
        && limits.monitor_window >= 2
        && limits.final_residual_max.len() == inputs.residual_history.len();
    let mut evidence = Vec::new();
    for (equation, &limit) in &limits.final_residual_max {
        let value = inputs
            .residual_history
            .get(equation)
            .and_then(|samples| samples.last().copied())
            .filter(|sample| sample.is_finite() && *sample >= 0.0);
        pass &= within_limit(value, limit);
        evidence.push(Evidence {
            quantity: format!("final_residual.{equation}"),
            unit: "1".into(),
            value,
        });
    }
    for (monitor, &limit) in &limits.monitor_relative_span_max {
        let value = inputs
            .monitor_history
            .get(monitor)
            .and_then(|samples| samples.get(samples.len().checked_sub(limits.monitor_window)?..))
            .and_then(relative_span);
        pass &= within_limit(value, limit);
        evidence.push(Evidence {
            quantity: format!("relative_span.{monitor}"),
            unit: "1".into(),
            value,
        });
    }
    convergence_outcome(
        pass,
        "Final residuals and monitor spans meet the declared limits.",
        "Residual or monitor evidence is missing, invalid, or outside the declared limits.",
        evidence,
    )
}

pub fn fea_convergence(inputs: &VerificationInputs, limits: &FeaConvergence) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    let solver = inputs.solver;
    let value = solver
        .residual_force_norm_n
        .filter(|value| value.is_finite() && *value >= 0.0);
    convergence_outcome(
        solver.converged == Some(true) && within_limit(value, limits.residual_force_max_n),
        "The solver converged within the residual force limit.",
        "Solver convergence or the residual force limit could not be confirmed.",
        vec![
            Evidence {
                quantity: "solver_converged".into(),
                unit: "1".into(),
                value: solver.converged.map(|value| f64::from(u8::from(value))),
            },
            Evidence {
                quantity: "residual_force_norm".into(),
                unit: "N".into(),
                value,
            },
        ],
    )
}

fn within_limit(value: Option<f64>, limit: f64) -> bool {
    limit.is_finite() && limit >= 0.0 && value.is_some_and(|value| value <= limit)
}

fn relative_span(samples: &[f64]) -> Option<f64> {
    let (&first, rest) = samples.split_first()?;
    let mut min = first;
    let mut max = first;
    for &value in rest {
        if !value.is_finite() {
            return None;
        }
        min = min.min(value);
        max = max.max(value);
    }
    if !first.is_finite() {
        return None;
    }
    let scale = min.abs().max(max.abs());
    Some(if scale == 0.0 {
        0.0
    } else {
        max / scale - min / scale
    })
}

fn convergence_outcome(
    pass: bool,
    passed: &str,
    failed: &str,
    evidence: Vec<Evidence>,
) -> CheckOutcome {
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
