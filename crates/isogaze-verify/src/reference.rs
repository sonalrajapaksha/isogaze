use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::{
    CfdReferenceQuantity, CheckDefinition, CheckOutcome, ReferenceBeam, ReferenceComparison,
    ResultKind, Verdict, VerificationInputs, check_outcome, measurement, unsupported_result,
    within_tolerance,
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
            version: 3,
            applies_to: ResultKind::CalculixLinearCantilever,
            method: "Compare measured signed tip deflection against the declared Euler–Bernoulli reference, where shear and the clamped root move the exact answer by less than the tolerance. Warn elsewhere.",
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
    if let Some(reference) = inputs.reference
        && reference.measured.is_finite()
        && reference.expected.is_finite()
        && tolerance.relative >= 0.
        && let Some(beam) = inputs.reference_beam
        && let Some(outcome) = beam.outside_simple_theory(tolerance.relative)
    {
        return outcome;
    }
    compare(inputs.reference, tolerance, "m")
}

const SHEAR_COEFFICIENT: f64 = 0.6;
const LARGEST_ROOT_SHIFT: f64 = 0.34;
const TESTED_WIDTH_TO_HEIGHT: RangeInclusive<f64> = 0.25..=8.;
const TESTED_POISSON_RATIO: RangeInclusive<f64> = 0.1..=0.45;
const TESTED_LENGTH_TO_WIDEST_SIDE: f64 = 5.;

impl ReferenceBeam {
    fn theory_gap(&self) -> RangeInclusive<f64> {
        let shear =
            SHEAR_COEFFICIENT * (1. + self.poisson_ratio) * (self.height_m / self.length_m).powi(2);
        let widest = self.width_m.max(self.height_m);
        let root = 3. * LARGEST_ROOT_SHIFT * self.poisson_ratio.powi(2) * widest / self.length_m;
        shear - root..=shear
    }

    fn outside_simple_theory(&self, tolerance: f64) -> Option<CheckOutcome> {
        let gap = self.theory_gap();
        let largest = gap.start().abs().max(gap.end().abs());
        let shape = self.width_m / self.height_m;
        let slenderness = self.length_m / self.width_m.max(self.height_m);
        let tested = TESTED_WIDTH_TO_HEIGHT.contains(&shape)
            && TESTED_POISSON_RATIO.contains(&self.poisson_ratio)
            && slenderness >= TESTED_LENGTH_TO_WIDEST_SIDE;
        let reason = if !tested {
            format!(
                "Euler–Bernoulli theory has not been shown to apply to this beam, so the result was not compared with it. Its error was measured for a width to height ratio from {} to {}, a Poisson ratio from {} to {} and a length of at least {} times the widest side, while this beam has {shape:.3}, {} and {slenderness:.3}.",
                TESTED_WIDTH_TO_HEIGHT.start(),
                TESTED_WIDTH_TO_HEIGHT.end(),
                TESTED_POISSON_RATIO.start(),
                TESTED_POISSON_RATIO.end(),
                TESTED_LENGTH_TO_WIDEST_SIDE,
                self.poisson_ratio
            )
        } else if largest > tolerance {
            format!(
                "Euler–Bernoulli theory leaves out shear and the stiffening of the clamped root. For this beam they change the deflection by {:+.2}% to {:+.2}%, which is more than the tolerance of {:.2}%, so the result was not compared with it.",
                100. * gap.start(),
                100. * gap.end(),
                100. * tolerance
            )
        } else {
            return None;
        };
        Some(CheckOutcome {
            verdict: Verdict::Warn,
            reason,
            evidence: vec![
                measurement("lowest_theory_gap", "1", *gap.start()),
                measurement("highest_theory_gap", "1", *gap.end()),
                measurement("allowed_theory_gap", "1", tolerance),
            ],
        })
    }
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
