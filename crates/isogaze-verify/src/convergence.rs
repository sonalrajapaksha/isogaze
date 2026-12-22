use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, Evidence, ResultKind, Verdict, VerificationInputs,
    check_outcome, unsupported_result,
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
    let solver = inputs.solver;
    let value = solver
        .residual_force_norm_n
        .filter(|value| value.is_finite() && *value >= 0.0);
    let mut outcome = check_outcome(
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
    );
    if solver.converged == Some(true)
        && solver.residual_force_norm_n.is_none()
        && limits.residual_force_max_n.is_finite()
        && limits.residual_force_max_n >= 0.0
    {
        outcome.verdict = Verdict::Warn;
        outcome.reason =
            "The direct static solve completed without reporting a force residual norm.".into();
    }
    outcome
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
