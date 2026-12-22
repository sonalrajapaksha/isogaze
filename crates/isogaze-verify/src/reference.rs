use serde::{Deserialize, Serialize};

use crate::{
    CfdReferenceQuantity, CheckDefinition, CheckOutcome, ReferenceComparison, ResultKind, Verdict,
    VerificationInputs, check_outcome, measurement, unsupported_result, within_tolerance,
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReferenceTolerance {
    pub absolute: f64,
    pub relative: f64,
}

impl ReferenceTolerance {
    pub fn cfd_definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "cfd.reference-comparison",
            version: 1,
            applies_to: ResultKind::SimpleFoamLaminarDuct,
            method: "Compare the measured flow or pressure drop against the declared Hagen–Poiseuille reference.",
            thresholds: self,
        }
    }

    pub fn fea_definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "fea.reference-comparison",
            version: 1,
            applies_to: ResultKind::CalculixLinearCantilever,
            method: "Compare measured signed tip deflection against the declared Euler–Bernoulli reference.",
            thresholds: self,
        }
    }
}

pub fn cfd_reference_comparison(
    inputs: &VerificationInputs,
    tolerance: &ReferenceTolerance,
) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };
    let unit = match inputs.reference_quantity {
        Some(CfdReferenceQuantity::PressureDrop) => "Pa",
        _ => "m³/s",
    };
    let mut outcome = compare(inputs.reference, tolerance, unit);
    if let Some(section) = inputs.reference_section {
        outcome.evidence.extend(
            [
                ("declared_section_area", section.declared_area_m2),
                ("meshed_inlet_area", section.inlet_area_m2),
                ("meshed_outlet_area", section.outlet_area_m2),
                (
                    "allowed_inlet_area_difference",
                    section.allowed_inlet_difference_m2,
                ),
                (
                    "allowed_outlet_area_difference",
                    section.allowed_outlet_difference_m2,
                ),
            ]
            .map(|(quantity, area)| measurement(quantity, "m²", area)),
        );
    }
    outcome
}

pub fn fea_reference_comparison(
    inputs: &VerificationInputs,
    tolerance: &ReferenceTolerance,
) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    compare(inputs.reference, tolerance, "m")
}

fn compare(
    reference: Option<ReferenceComparison>,
    tolerance: &ReferenceTolerance,
    unit: &str,
) -> CheckOutcome {
    let Some(reference) = reference else {
        return CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The case supplies no analytic reference.".into(),
            evidence: Vec::new(),
        };
    };
    let error = (reference.measured - reference.expected).abs();
    let scale = reference.expected.abs();
    check_outcome(
        within_tolerance(error, scale, tolerance.absolute, tolerance.relative),
        "Measured value agrees with the analytic reference within tolerance.",
        "The reference or tolerance is invalid, or the measured value differs beyond tolerance.",
        vec![
            measurement("measured", unit, reference.measured),
            measurement("expected", unit, reference.expected),
            measurement("absolute_error", unit, error),
            measurement(
                "allowed_error",
                unit,
                tolerance.absolute + tolerance.relative * scale,
            ),
        ],
    )
}
