use std::collections::BTreeMap;

use isogaze_core::operators::balance::sum_nodal_forces;
use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, Evidence, ResultKind, Verdict, VerificationInputs,
    check_outcome, measurement, resultant, unsupported_result, within_limit,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CfdConvergence {
    pub initial_residual_max: BTreeMap<String, f64>,
    pub monitor_relative_span_max: BTreeMap<String, f64>,
    pub monitor_window: usize,
}

impl CfdConvergence {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "cfd.residuals",
            version: 2,
            applies_to: ResultKind::SimpleFoamLaminarDuct,
            method: "Check initial equation residuals of the last iteration and monitor relative spans over the trailing iteration window.",
            thresholds: self,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FeaConvergence {
    pub residual_to_load_max: f64,
}

impl FeaConvergence {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "fea.convergence",
            version: 3,
            applies_to: ResultKind::CalculixLinearCantilever,
            method: "Require a completed solve and check the equilibrium residual that Isogaze computes: the Euclidean norm of solver internal nodal force minus applied load over unconstrained degrees of freedom, plus the output rounding bound, against a fraction of the applied load norm.",
            thresholds: self,
        }
    }
}

pub fn cfd_convergence(inputs: &VerificationInputs, limits: &CfdConvergence) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };

    let judged = |equation: &&String| !inputs.exempt_residuals.contains_key(*equation);
    let judged_limits = limits
        .initial_residual_max
        .iter()
        .filter(|(equation, _)| judged(equation));
    let mut pass = judged_limits.clone().count() > 0
        && !limits.monitor_relative_span_max.is_empty()
        && limits.monitor_window >= 2
        && judged_limits.clone().count() == inputs.residual_history.keys().filter(judged).count();
    let last_residual = |equation: &str| {
        inputs
            .residual_history
            .get(equation)
            .and_then(|samples| samples.last().copied())
            .filter(|sample| sample.is_finite() && *sample >= 0.0)
    };
    let mut evidence = Vec::new();
    for (equation, &limit) in judged_limits {
        let value = last_residual(equation);
        pass &= within_limit(value, limit);
        evidence.push(Evidence {
            quantity: format!("initial_residual.{equation}"),
            unit: "1".into(),
            value,
        });
    }
    for equation in inputs.exempt_residuals.keys() {
        evidence.push(Evidence {
            quantity: format!("exempt_initial_residual.{equation}"),
            unit: "1".into(),
            value: last_residual(equation),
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
    let mut outcome = check_outcome(
        pass,
        "Final residuals and monitor spans meet the declared limits.",
        "Residual or monitor evidence is missing, invalid, or outside the declared limits.",
        evidence,
    );
    for (equation, why) in &inputs.exempt_residuals {
        outcome
            .reason
            .push_str(&format!(" {equation} is exempt: {why}."));
    }
    outcome
}

pub fn fea_convergence(inputs: &VerificationInputs, limits: &FeaConvergence) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    let converged = inputs.solver.converged;
    let limit = sum_nodal_forces(inputs.applied_loads.iter().map(|load| load.force_n))
        .map_or(f64::NAN, |load| {
            limits.residual_to_load_max * resultant(load)
        });
    let valid_limit = limit.is_finite() && limit >= 0.0;
    let mut evidence = vec![Evidence {
        quantity: "solver_converged".into(),
        unit: "1".into(),
        value: converged.map(|value| f64::from(u8::from(value))),
    }];
    evidence.push(measurement("allowed_residual_norm", "N", limit));
    let Some(residual) = inputs.equilibrium_residual else {
        evidence.push(Evidence {
            quantity: "equilibrium_residual_norm".into(),
            unit: "N".into(),
            value: None,
        });
        let incomplete = converged == Some(true) && valid_limit;
        return CheckOutcome {
            verdict: if incomplete {
                Verdict::Warn
            } else {
                Verdict::Fail
            },
            reason: if incomplete {
                "The solver completed, but no equilibrium residual was computed."
            } else {
                "Solver completion or the residual force limit could not be confirmed."
            }
            .into(),
            evidence,
        };
    };
    evidence.extend([
        measurement("equilibrium_residual_norm", "N", residual.norm_n),
        measurement("maximum_nodal_residual", "N", residual.maximum_n),
        measurement("output_rounding_norm", "N", residual.output_rounding_norm_n),
        measurement(
            "free_degrees_of_freedom",
            "1",
            residual.free_degrees_of_freedom as f64,
        ),
    ]);
    let valid_residual = residual.free_degrees_of_freedom > 0
        && [
            residual.norm_n,
            residual.maximum_n,
            residual.output_rounding_norm_n,
        ]
        .into_iter()
        .all(|value| value.is_finite() && value >= 0.0);
    let pass =
        converged == Some(true) && valid_residual && within_limit(Some(residual.norm_n), limit);
    let mut outcome = check_outcome(
        pass,
        "The solver completed and the equilibrium residual computed by Isogaze is within the limit.",
        "Solver completion is unconfirmed, or the equilibrium residual computed by Isogaze is invalid or exceeds the limit.",
        evidence,
    );
    if pass && residual.norm_n + residual.output_rounding_norm_n > limit {
        outcome.verdict = Verdict::Warn;
        outcome.reason =
            "Rounding in the solver output is too coarse to confirm the equilibrium residual limit."
                .into();
    }
    outcome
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
