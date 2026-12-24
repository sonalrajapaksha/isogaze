use crate::{
    CfdMeshLimits, CfdMeshQuality, CheckOutcome, FeaMeshLimits, FeaMeshQuality, MeshFailure,
    ReportCheck, ReportError, Verdict, check_outcome, measurement,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ExpectedValue {
    pub name: String,
    pub unit: String,
    pub measured: f64,
    pub expected: Option<f64>,
    pub relative_tolerance: f64,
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
