use std::collections::BTreeSet;

use isogaze_verify::{
    CfdBounds, CfdConvergence, CfdMeshLimits, FeaBounds, FeaConvergence, FeaMeshLimits,
    ForceBalanceTolerance, MassBalanceTolerance, ReferenceTolerance, Verdict, VerificationInputs,
    cfd_boundary_consistency, cfd_bounds, cfd_conservation, cfd_convergence, cfd_mesh_quality,
    cfd_reference_comparison, fea_boundary_consistency, fea_bounds, fea_conservation,
    fea_convergence, fea_mesh_quality, fea_reference_comparison,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    id: String,
    inputs: VerificationInputs,
    check: Option<String>,
}

#[test]
fn b16_every_check_passes_clean_and_flags_its_seeded_defect() {
    let mut clean = BTreeSet::new();
    let mut detected = BTreeSet::new();
    let mut false_warnings = 0;
    let mut clean_checks = 0;
    let mut errors = Vec::new();
    for line in include_str!("../../../fixtures/phase-06/verification.jsonl").lines() {
        let case: Case = serde_json::from_str(line).unwrap();
        let outcomes = evaluate(&case.inputs);
        if let Some(check) = case.check {
            let actual = outcomes
                .iter()
                .find(|(id, _)| *id == check)
                .map(|(_, verdict)| *verdict);
            if actual == Some(Verdict::Fail) {
                assert!(detected.insert(check), "Repeated seeded check {}", case.id);
            } else {
                errors.push(format!(
                    "{} expected {check} to fail, found {actual:?}",
                    case.id
                ));
            }
        } else {
            for (id, verdict) in outcomes {
                clean_checks += 1;
                if verdict == Verdict::Warn {
                    false_warnings += 1;
                }
                if verdict == Verdict::Pass {
                    assert!(clean.insert(id.to_owned()), "Repeated reference check {id}");
                } else {
                    errors.push(format!(
                        "{id} expected Pass on {}, found {verdict:?}",
                        case.id
                    ));
                }
            }
        }
    }
    let rate = 100.0 * f64::from(false_warnings) / f64::from(clean_checks);
    println!(
        "B16: {} clean passes, {} detected defects, {false_warnings}/{clean_checks} false warnings ({rate:.1}%)",
        clean.len(),
        detected.len()
    );
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert_eq!(clean_checks, 12);
    assert_eq!(detected, clean);
}

fn evaluate(inputs: &VerificationInputs) -> [(&'static str, Verdict); 6] {
    let reference = ReferenceTolerance {
        absolute: 1e-12,
        relative: 0.01,
    };
    match inputs {
        VerificationInputs::SimpleFoamLaminarDuct(_) => {
            let convergence = CfdConvergence {
                initial_residual_max: [("p".into(), 1e-5), ("Ux".into(), 1e-5)].into(),
                monitor_relative_span_max: [("volume_flow".into(), 0.001)].into(),
                monitor_window: 3,
            };
            let mesh = CfdMeshLimits {
                minimum_volume_m3: 0.0,
                maximum_non_orthogonality_deg: 65.0,
                maximum_skewness: 4.0,
                maximum_aspect_ratio: 10.0,
            };
            let balance = MassBalanceTolerance {
                declared_inflow_kg_s: std::f64::consts::FRAC_PI_8,
                relative: 1e-6,
            };
            let bounds = CfdBounds {
                absolute_pressure_max_pa: Some(200_000.0),
                temperature_max_k: None,
                velocity_max_m_s: None,
            };
            [
                (
                    convergence.definition().id,
                    cfd_convergence(inputs, &convergence).verdict,
                ),
                (
                    mesh.definition().id,
                    cfd_mesh_quality(inputs, &mesh).verdict,
                ),
                (
                    balance.definition().id,
                    cfd_conservation(inputs, &balance).verdict,
                ),
                (bounds.definition().id, cfd_bounds(inputs, &bounds).verdict),
                (
                    isogaze_verify::cfd_boundary_definition().id,
                    cfd_boundary_consistency(inputs).verdict,
                ),
                (
                    reference.cfd_definition().id,
                    cfd_reference_comparison(inputs, &reference).verdict,
                ),
            ]
        }
        VerificationInputs::CalculixLinearCantilever(_) => {
            let convergence = FeaConvergence {
                residual_to_load_max: 0.001,
            };
            let mesh = FeaMeshLimits {
                minimum_scaled_jacobian: 0.2,
                maximum_aspect_ratio: 10.0,
                maximum_distortion: 0.5,
            };
            let balance = ForceBalanceTolerance { relative: 1e-6 };
            let bounds = FeaBounds {
                maximum_displacement_ratio: 0.01,
            };
            [
                (
                    convergence.definition().id,
                    fea_convergence(inputs, &convergence).verdict,
                ),
                (
                    mesh.definition().id,
                    fea_mesh_quality(inputs, &mesh).verdict,
                ),
                (
                    balance.definition().id,
                    fea_conservation(inputs, &balance).verdict,
                ),
                (bounds.definition().id, fea_bounds(inputs, &bounds).verdict),
                (
                    isogaze_verify::fea_boundary_definition().id,
                    fea_boundary_consistency(inputs).verdict,
                ),
                (
                    reference.fea_definition().id,
                    fea_reference_comparison(inputs, &reference).verdict,
                ),
            ]
        }
    }
}

#[test]
fn pinned_calculix_tip_displacement_meets_reference_tolerance() {
    #[derive(Deserialize)]
    struct CapturedReference {
        reference: isogaze_verify::ReferenceComparison,
        tolerance: ReferenceTolerance,
    }

    let captured: CapturedReference = serde_json::from_str(include_str!(
        "../../../fixtures/phase-06/calculix-reference.json"
    ))
    .unwrap();
    let case: Case = serde_json::from_str(
        include_str!("../../../fixtures/phase-06/verification.jsonl")
            .lines()
            .find(|line| line.contains("calculix-linear-cantilever"))
            .unwrap(),
    )
    .unwrap();
    let VerificationInputs::CalculixLinearCantilever(mut inputs) = case.inputs else {
        unreachable!()
    };
    inputs.reference = Some(captured.reference);
    let outcome = fea_reference_comparison(
        &VerificationInputs::CalculixLinearCantilever(inputs),
        &captured.tolerance,
    );
    assert_eq!(outcome.verdict, Verdict::Pass, "{outcome:?}");
}
