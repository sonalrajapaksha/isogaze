use crate::{CheckOutcome, ReportCheck, ReportError, Verdict, check_outcome, measurement};
use serde_json::json;

pub fn elastic_stability(
    positive_definite: bool,
    temperature_within_table: bool,
    observed_temp_k: Option<f64>,
    table_range_k: Option<[f64; 2]>,
) -> Result<ReportCheck, ReportError> {
    let mut evidence = Vec::new();
    if let Some(t) = observed_temp_k {
        evidence.push(measurement("operating_temperature", "K", t));
    }
    if let Some([lo, hi]) = table_range_k {
        evidence.push(measurement("table_min_temperature", "K", lo));
        evidence.push(measurement("table_max_temperature", "K", hi));
    }
    let ok = positive_definite && temperature_within_table;
    let fail_reason = if !positive_definite {
        "The elastic stiffness tensor is not positive definite."
    } else {
        "The operating temperature lies outside the tabulated temperature range of the material. Add data covering this temperature."
    };
    ReportCheck::new(
        "material.elastic-stability",
        1,
        "Verify positive-definiteness of the elastic stiffness tensor and confirm that operating temperatures stay inside any tabulated temperature-dependent material data.",
        json!({"positive_definite": true, "temperature_within_table": true}),
        check_outcome(
            ok,
            "The elastic stiffness tensor is positive definite and operating temperatures stay inside the material table.",
            fail_reason,
            evidence,
        ),
    )
}

pub fn creep_time_resolution(
    increments: u32,
    max_creep_strain: f64,
    min_increments: u32,
) -> Result<ReportCheck, ReportError> {
    let ok = increments >= min_increments && max_creep_strain.is_finite();
    ReportCheck::new(
        "creep.time-resolution",
        1,
        "Verify that the viscoplastic or creep step resolved the time history with enough converged increments and finite inelastic strain.",
        json!({"min_increments": min_increments}),
        check_outcome(
            ok,
            "The time-dependent step converged with sufficient time increments.",
            "Too few time increments were taken for creep or rate-dependent integration. Reduce the maximum increment size.",
            vec![
                measurement("accepted_increments", "1", f64::from(increments)),
                measurement("max_inelastic_strain", "1", max_creep_strain),
            ],
        ),
    )
}

pub fn hyperelastic_stability(
    drucker_stable: bool,
    element_suitable: bool,
    detail: &str,
) -> Result<ReportCheck, ReportError> {
    let ok = drucker_stable && element_suitable;
    let outcome = if ok {
        CheckOutcome {
            verdict: Verdict::Pass,
            reason: "The hyperelastic, foam or viscoelastic law satisfies Drucker stability and uses suitable elements.".into(),
            evidence: Vec::new(),
        }
    } else {
        CheckOutcome {
            verdict: Verdict::Fail,
            reason: detail.into(),
            evidence: Vec::new(),
        }
    };
    ReportCheck::new(
        "hyperelastic.stability",
        1,
        "Evaluate Drucker stability along uniaxial, equibiaxial and planar shear paths and check element suitability for near-incompressibility.",
        json!({"drucker_stable": true, "nearly_incompressible_element_safe": true}),
        outcome,
    )
}

pub fn user_material_sandbox(
    compiled_in_container: bool,
    source_bytes: usize,
) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "user-material.sandbox",
        1,
        "Confirm that the user material law was compiled and executed solely inside the isolated solver container.",
        json!({"container_only": true}),
        check_outcome(
            compiled_in_container && source_bytes > 0,
            "The user material law was compiled and executed inside the isolated solver container.",
            "The user material law did not complete container-isolated compilation and execution.",
            vec![measurement("source_bytes", "bytes", source_bytes as f64)],
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elastic_checks_require_both_stiffness_and_temperature_coverage() {
        for (positive, covered, expected) in [
            (true, true, Verdict::Pass),
            (false, true, Verdict::Fail),
            (true, false, Verdict::Fail),
        ] {
            let report = elastic_stability(positive, covered, None, None).unwrap();
            assert_eq!(report.outcome.verdict, expected);
        }
    }

    #[test]
    fn accepts_the_minimum_creep_resolution_and_rejects_one_less() {
        assert_eq!(
            creep_time_resolution(5, 0.001, 5).unwrap().outcome.verdict,
            Verdict::Pass
        );
        assert_eq!(
            creep_time_resolution(4, 0.001, 5).unwrap().outcome.verdict,
            Verdict::Fail
        );
    }

    #[test]
    fn stable_energy_cannot_make_an_unsuitable_element_pass() {
        let check = hyperelastic_stability(true, false, "Volumetric locking").unwrap();
        assert_eq!(check.outcome.verdict, Verdict::Fail);
        assert_eq!(check.outcome.reason, "Volumetric locking");
    }

    #[test]
    fn source_size_alone_cannot_prove_isolation() {
        assert_eq!(
            user_material_sandbox(false, 128).unwrap().outcome.verdict,
            Verdict::Fail
        );
    }
}
