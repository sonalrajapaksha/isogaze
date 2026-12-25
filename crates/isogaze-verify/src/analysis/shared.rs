use crate::{
    CfdMeshLimits, CfdMeshQuality, CheckOutcome, FeaMeshLimits, FeaMeshQuality, MeshFailure,
    ReportCheck, ReportError, Verdict, check_outcome, measurement, resultant,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MOMENT_BALANCE_LIMIT: f64 = 0.01;

#[derive(Debug, Clone, PartialEq)]
pub struct ExpectedValue {
    pub name: String,
    pub unit: String,
    pub measured: f64,
    pub expected: Option<f64>,
    pub relative_tolerance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MomentBalance {
    pub applied_n_m: [f64; 3],
    pub reaction_n_m: [f64; 3],
    pub smallest_scale_n_m: f64,
}

impl MomentBalance {
    fn relative_net(&self, smallest_scale_n_m: f64) -> f64 {
        let net = resultant(std::array::from_fn(|axis| {
            self.applied_n_m[axis] + self.reaction_n_m[axis]
        }));
        let scale = largest_or_nan(
            [
                resultant(self.applied_n_m),
                resultant(self.reaction_n_m),
                smallest_scale_n_m,
            ]
            .into_iter(),
        );
        if net == 0. { 0. } else { net / scale }
    }
}

pub(super) fn largest_or_nan(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(0., |largest, value| {
        if largest.is_nan() || value.is_nan() {
            f64::NAN
        } else {
            largest.max(value)
        }
    })
}

pub fn moment_balance(
    id: &'static str,
    steps: &[MomentBalance],
) -> Result<ReportCheck, ReportError> {
    let smallest = largest_or_nan(steps.iter().map(|step| step.smallest_scale_n_m));
    let net = largest_or_nan(steps.iter().map(|step| step.relative_net(smallest)));
    ReportCheck::new(
        id,
        1,
        "At the end of each step, add the moments of the applied forces and of the support reactions about the middle of the supports. Use the deformed shape for large displacement. Divide the sum by the larger of the two, but at least by half the sum of the single moments without their signs, and by a small moment that follows from the largest force of all steps.",
        MOMENT_BALANCE_LIMIT,
        check_outcome(
            !steps.is_empty() && net.is_finite() && net <= MOMENT_BALANCE_LIMIT,
            "The moments of the loads and of the reactions balance.",
            "The moments of the loads and of the reactions do not balance, so the solver stopped before it reached equilibrium.",
            vec![measurement("largest_net_moment_relative", "1", net)],
        ),
    )
}

pub fn solver_finished(finished: bool, detail: &str) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "analysis.solver-finished",
        1,
        "Read the end of the solver log and require the message of a normal end without an error line.",
        (),
        check_outcome(
            finished,
            "The solver finished every step without an error.",
            detail,
            Vec::new(),
        ),
    )
}

pub fn finite_element_mesh(
    quality: Option<FeaMeshQuality>,
    limits: &FeaMeshLimits,
) -> Result<ReportCheck, ReportError> {
    let failures = quality.map(|quality| limits.failures(&quality));
    mesh_check(
        failures,
        limits,
        quality.map_or(Vec::new(), |quality| {
            vec![
                measurement(
                    "minimum_scaled_jacobian",
                    "1",
                    quality.minimum_scaled_jacobian,
                ),
                measurement("maximum_aspect_ratio", "1", quality.maximum_aspect_ratio),
                measurement("maximum_distortion", "1", quality.maximum_distortion),
            ]
        }),
    )
}

pub fn finite_volume_mesh(
    quality: Option<CfdMeshQuality>,
    limits: &CfdMeshLimits,
) -> Result<ReportCheck, ReportError> {
    let failures = quality.map(|quality| limits.failures(&quality));
    mesh_check(
        failures,
        limits,
        quality.map_or(Vec::new(), |quality| {
            vec![
                measurement("minimum_volume", "m³", quality.minimum_volume_m3),
                measurement(
                    "maximum_non_orthogonality",
                    "deg",
                    quality.maximum_non_orthogonality_deg,
                ),
                measurement("maximum_skewness", "1", quality.maximum_skewness),
                measurement("maximum_aspect_ratio", "1", quality.maximum_aspect_ratio),
            ]
        }),
    )
}

fn mesh_check(
    failures: Option<Vec<MeshFailure>>,
    limits: impl serde::Serialize,
    evidence: Vec<crate::Evidence>,
) -> Result<ReportCheck, ReportError> {
    let failed = match &failures {
        None => "The mesh quality could not be measured.".to_owned(),
        Some(failures) => failures
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; "),
    };
    ReportCheck::new(
        "analysis.mesh-quality",
        1,
        "Measure every element of the mesh and compare the worst values with the limits for its shape.",
        limits,
        check_outcome(
            failures.is_some_and(|failures| failures.is_empty()),
            "Every element meets the quality limits.",
            &failed,
            evidence,
        ),
    )
}

pub fn expected_values(outputs: &[ExpectedValue]) -> Result<ReportCheck, ReportError> {
    let mut evidence = Vec::new();
    let mut failed = Vec::new();
    let mut compared = 0;
    for output in outputs {
        evidence.push(measurement(&output.name, &output.unit, output.measured));
        if !output.measured.is_finite() {
            failed.push(format!("{} has no value", output.name));
        }
        let Some(expected) = output.expected else {
            continue;
        };
        compared += 1;
        let error = (output.measured / expected - 1.).abs();
        evidence.push(measurement(
            &format!("{}.expected", output.name),
            &output.unit,
            expected,
        ));
        evidence.push(measurement(
            &format!("{}.relative_error", output.name),
            "1",
            error,
        ));
        if !error.is_finite() || error > output.relative_tolerance {
            failed.push(format!(
                "{} is {:.6e} {} and {expected:.6e} was expected within {}%",
                output.name,
                output.measured,
                output.unit,
                100. * output.relative_tolerance
            ));
        }
    }
    let outcome = if failed.is_empty() && compared == 0 {
        CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The case gives no expected value, so no size check was possible.".into(),
            evidence,
        }
    } else {
        check_outcome(
            failed.is_empty(),
            "Every requested value agrees with its expected value.",
            &failed.join("; "),
            evidence,
        )
    };
    ReportCheck::new(
        "analysis.expected-values",
        1,
        "Compare each requested value with the expected value of the case, which comes from a hand formula or another source.",
        (),
        outcome,
    )
}

pub fn mode_resolution(
    id: &'static str,
    midside_deviation: &[f64],
    limit: f64,
) -> Result<ReportCheck, ReportError> {
    let worst = midside_deviation
        .iter()
        .copied()
        .fold(0., |a: f64, b| if b.is_nan() { b } else { a.max(b) });
    let coarse: Vec<_> = midside_deviation
        .iter()
        .enumerate()
        .filter(|(_, deviation)| deviation.is_nan() || **deviation > limit)
        .map(|(mode, _)| (mode + 1).to_string())
        .collect();
    ReportCheck::new(
        id,
        1,
        "For each mode, measure how far the middle node of an element edge moves away from the straight line between its corner nodes, relative to the largest movement. A half wave on two quadratic elements gives 0.29.",
        limit,
        check_outcome(
            coarse.is_empty() && !midside_deviation.is_empty(),
            "The mesh has at least two elements for each half wave of every mode.",
            &format!(
                "The mesh is too coarse for mode {}. Use smaller elements or ask for fewer modes.",
                coarse.join(", ")
            ),
            vec![measurement("largest_midside_deviation", "1", worst)],
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_released_bar_is_judged_by_the_forces_of_its_loaded_step() {
        let loaded = MomentBalance {
            applied_n_m: [0.; 3],
            reaction_n_m: [0., 1e-11, 0.],
            smallest_scale_n_m: 2.1,
        };
        let released = MomentBalance {
            applied_n_m: [0.; 3],
            reaction_n_m: [0., 5.5e-16, 0.],
            smallest_scale_n_m: 1e-15,
        };
        let still_bent = MomentBalance {
            reaction_n_m: [0., 0.5, 0.],
            ..released
        };
        let verdict = |steps: &[MomentBalance]| {
            moment_balance("nonlinear.moment-balance", steps)
                .unwrap()
                .outcome
                .verdict
        };
        assert_eq!(verdict(&[loaded, released]), Verdict::Pass);
        assert_eq!(verdict(&[loaded, still_bent]), Verdict::Fail);
    }

    #[test]
    fn a_strip_whose_support_carries_less_than_half_of_the_moment_is_flagged() {
        let accepted_by_the_solver = MomentBalance {
            applied_n_m: [0., -33.510_321_64, 0.],
            reaction_n_m: [0., 14.844, 0.],
            smallest_scale_n_m: 1.7,
        };
        let balanced = MomentBalance {
            reaction_n_m: [0., 33.5, 0.],
            ..accepted_by_the_solver
        };
        let unknown = MomentBalance {
            reaction_n_m: [f64::NAN, 0., 0.],
            ..balanced
        };
        let verdict = |steps: &[MomentBalance]| {
            moment_balance("nonlinear.moment-balance", steps)
                .unwrap()
                .outcome
                .verdict
        };
        assert_eq!(verdict(&[balanced]), Verdict::Pass);
        assert_eq!(verdict(&[accepted_by_the_solver, balanced]), Verdict::Fail);
        assert_eq!(verdict(&[balanced, unknown]), Verdict::Fail);
        assert_eq!(verdict(&[]), Verdict::Fail);
    }
}
