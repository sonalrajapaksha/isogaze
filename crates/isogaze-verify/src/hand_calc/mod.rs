mod elements;

use crate::{CheckOutcome, Evidence, ReportCheck, ReportError, Verdict};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use elements::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HandCalcQuantity {
    pub value: f64,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HandCalcStep {
    pub label: String,
    pub formula: String,
    pub value: f64,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HandCalcRangeCheck {
    pub parameter: String,
    pub actual: f64,
    pub allowed: String,
    pub in_range: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HandCalcResult {
    pub domain: String,
    pub case_name: String,
    pub primary_value: f64,
    pub primary_unit: String,
    pub outputs: BTreeMap<String, HandCalcQuantity>,
    pub steps: Vec<HandCalcStep>,
    pub source: String,
    pub valid_range: Vec<HandCalcRangeCheck>,
    pub within_valid_range: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum HandCalcError {
    #[error("{field} must be finite and {requirement}, found {value}")]
    InvalidInput {
        field: &'static str,
        requirement: &'static str,
        value: f64,
    },
    #[error("{0}")]
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "domain", rename_all = "snake_case")]
pub enum HandCalcRequest {
    Beam(BeamInput),
    Plate(PlateInput),
    Bolt(BoltInput),
    Weld(WeldInput),
    Shaft(ShaftInput),
    Bearing(BearingInput),
    Spring(SpringInput),
    PressureVessel(PressureVesselInput),
    Column(ColumnInput),
    ContactStress(ContactStressInput),
}

pub fn evaluate(request: &HandCalcRequest) -> Result<HandCalcResult, HandCalcError> {
    match request {
        HandCalcRequest::Beam(input) => beam(input),
        HandCalcRequest::Plate(input) => plate(input),
        HandCalcRequest::Bolt(input) => bolt(input),
        HandCalcRequest::Weld(input) => weld(input),
        HandCalcRequest::Shaft(input) => shaft(input),
        HandCalcRequest::Bearing(input) => bearing(input),
        HandCalcRequest::Spring(input) => spring(input),
        HandCalcRequest::PressureVessel(input) => pressure_vessel(input),
        HandCalcRequest::Column(input) => column(input),
        HandCalcRequest::ContactStress(input) => contact_stress(input),
    }
}

pub fn compare_with_solve(
    estimate: &HandCalcResult,
    solved_value: f64,
    warn_relative: f64,
) -> Result<ReportCheck, ReportError> {
    let hand = estimate.primary_value;
    let scale = hand.abs().max(solved_value.abs()).max(1e-30);
    let relative_difference = (solved_value - hand).abs() / scale;
    let close = estimate.within_valid_range
        && relative_difference.is_finite()
        && relative_difference <= warn_relative;
    let verdict = if close { Verdict::Pass } else { Verdict::Warn };
    let reason = if close {
        format!(
            "Solved value ({solved_value:.4e} {}) agrees with the {} hand estimate ({hand:.4e} {}) within {:.1}%.",
            estimate.primary_unit,
            estimate.case_name,
            estimate.primary_unit,
            relative_difference * 100.0
        )
    } else {
        format!(
            "Solved value ({solved_value:.4e} {}) differs from the {} hand estimate ({hand:.4e} {}) by {:.1}%. Check boundary conditions, load units, shear deformation, or 3D effects.",
            estimate.primary_unit,
            estimate.case_name,
            estimate.primary_unit,
            relative_difference * 100.0
        )
    };
    let limits = estimate
        .valid_range
        .iter()
        .map(|check| {
            format!(
                "{} = {:.4e} ({})",
                check.parameter, check.actual, check.allowed
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let formulas = estimate
        .steps
        .iter()
        .filter(|step| step.unit == estimate.primary_unit && step.value == hand)
        .map(|step| step.formula.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let reason = format!(
        "{reason} Formula {formulas}. Validity checks {limits}. Source {}.",
        estimate.source
    );
    ReportCheck::new(
        "hand.estimate-comparison",
        1,
        "Compare the solved primary quantity against an automatic closed-form hand calculation when the geometry and boundary conditions fit a textbook model.",
        warn_relative,
        CheckOutcome {
            verdict,
            reason,
            evidence: vec![
                Evidence {
                    quantity: "hand_estimate".into(),
                    unit: estimate.primary_unit.clone(),
                    value: hand.is_finite().then_some(hand),
                },
                Evidence {
                    quantity: "solved_value".into(),
                    unit: estimate.primary_unit.clone(),
                    value: solved_value.is_finite().then_some(solved_value),
                },
                Evidence {
                    quantity: "relative_difference".into(),
                    unit: "1".into(),
                    value: relative_difference
                        .is_finite()
                        .then_some(relative_difference),
                },
            ],
        },
    )
}

pub(crate) fn require_positive(field: &'static str, value: f64) -> Result<f64, HandCalcError> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(HandCalcError::InvalidInput {
            field,
            requirement: "positive",
            value,
        })
    }
}

pub(crate) fn require_nonnegative(field: &'static str, value: f64) -> Result<f64, HandCalcError> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(HandCalcError::InvalidInput {
            field,
            requirement: "nonnegative",
            value,
        })
    }
}

pub(crate) fn require_poisson(field: &'static str, value: f64) -> Result<f64, HandCalcError> {
    if value.is_finite() && value > -1.0 && value < 0.5 {
        Ok(value)
    } else {
        Err(HandCalcError::InvalidInput {
            field,
            requirement: "between -1 and 0.5",
            value,
        })
    }
}

pub(crate) fn step(label: &str, formula: &str, value: f64, unit: &str) -> HandCalcStep {
    HandCalcStep {
        label: label.into(),
        formula: formula.into(),
        value,
        unit: unit.into(),
    }
}

pub(crate) fn range_check(
    parameter: &str,
    actual: f64,
    allowed: &str,
    in_range: bool,
) -> HandCalcRangeCheck {
    HandCalcRangeCheck {
        parameter: parameter.into(),
        actual,
        allowed: allowed.into(),
        in_range,
    }
}

#[expect(clippy::too_many_arguments)]
pub(crate) fn build_result(
    domain: &str,
    case_name: &str,
    primary_value: f64,
    primary_unit: &str,
    outputs: Vec<(&str, f64, &str)>,
    steps: Vec<HandCalcStep>,
    source: &str,
    valid_range: Vec<HandCalcRangeCheck>,
) -> HandCalcResult {
    let within_valid_range = valid_range.iter().all(|check| check.in_range);
    let mut warnings = Vec::new();
    for check in &valid_range {
        if !check.in_range {
            warnings.push(format!(
                "{} = {:.4e} is outside valid range ({})",
                check.parameter, check.actual, check.allowed
            ));
        }
    }
    let outputs = outputs
        .into_iter()
        .map(|(k, value, unit)| {
            (
                k.into(),
                HandCalcQuantity {
                    value,
                    unit: unit.into(),
                },
            )
        })
        .collect();
    HandCalcResult {
        domain: domain.into(),
        case_name: case_name.into(),
        primary_value,
        primary_unit: primary_unit.into(),
        outputs,
        steps,
        source: source.into(),
        valid_range,
        within_valid_range,
        warnings,
    }
}
