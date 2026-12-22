use isogaze_verify::{
    CfdConvergence, EquilibriumResidual, FeaConvergence, Verdict, VerificationInputs,
    cfd_convergence, fea_convergence,
};
use serde_json::json;

#[test]
fn cfd_checks_final_residuals_and_monitor_range() {
    let mut inputs: VerificationInputs = serde_json::from_value(json!({
        "kind": "simple-foam-laminar-duct",
        "residual_history": {"p": [0.01, 0.000001]},
        "monitor_history": {"flow": [2.0, 2.01, 2.0]},
        "mesh": null,
        "patch_fluxes": [],
        "expected_patches": [],
        "fields": [],
        "reference": null
    }))
    .unwrap();
    let limits = CfdConvergence {
        initial_residual_max: [("p".into(), 1e-5)].into(),
        monitor_relative_span_max: [("flow".into(), 0.05)].into(),
        monitor_window: 3,
    };

    let clean = cfd_convergence(&inputs, &limits);
    assert_eq!(clean.verdict, Verdict::Pass);
    assert_eq!(clean.evidence[0].value, Some(1e-6));

    let VerificationInputs::SimpleFoamLaminarDuct(data) = &mut inputs else {
        unreachable!()
    };
    data.monitor_history.get_mut("flow").unwrap()[1] = 3.0;
    assert_eq!(cfd_convergence(&inputs, &limits).verdict, Verdict::Fail);

    let VerificationInputs::SimpleFoamLaminarDuct(data) = &mut inputs else {
        unreachable!()
    };
    data.monitor_history.get_mut("flow").unwrap()[1] = 2.01;
    data.residual_history.get_mut("p").unwrap()[1] = 0.01;
    assert_eq!(cfd_convergence(&inputs, &limits).verdict, Verdict::Fail);

    let VerificationInputs::SimpleFoamLaminarDuct(data) = &mut inputs else {
        unreachable!()
    };
    data.residual_history.clear();
    let missing = cfd_convergence(&inputs, &limits);
    assert_eq!(missing.verdict, Verdict::Fail);
    assert_eq!(missing.evidence[0].value, None);
    assert_eq!(
        fea_convergence(
            &inputs,
            &FeaConvergence {
                residual_to_load_max: 1e-4,
            },
        )
        .verdict,
        Verdict::NotApplicable
    );
}

fn fea_inputs(
    converged: Option<bool>,
    residual: Option<EquilibriumResidual>,
) -> VerificationInputs {
    let force =
        |node_id, z| json!({"node_id": node_id, "position_m": [0, 0, 0], "force_n": [0, 0, z]});
    let mut inputs: VerificationInputs = serde_json::from_value(json!({
        "kind": "calculix-linear-cantilever",
        "solver": {"converged": converged},
        "mesh": null,
        "reactions": [force(1, 100.0)],
        "applied_loads": [force(2, -100.0)],
        "load_regions": [],
        "constraint_regions": [],
        "rigid_body_modes_constrained": null,
        "beam_length_m": 1.0,
        "fields": [],
        "reference": null
    }))
    .unwrap();
    let VerificationInputs::CalculixLinearCantilever(data) = &mut inputs else {
        unreachable!()
    };
    data.equilibrium_residual = residual;
    inputs
}

fn residual(norm_n: f64, output_rounding_norm_n: f64) -> EquilibriumResidual {
    EquilibriumResidual {
        norm_n,
        maximum_n: norm_n,
        output_rounding_norm_n,
        free_degrees_of_freedom: 12,
    }
}

const FEA_LIMITS: FeaConvergence = FeaConvergence {
    residual_to_load_max: 1e-5,
};

#[test]
fn fea_passes_only_a_completed_solve_with_a_resolved_small_residual() {
    let no_free_motion = EquilibriumResidual {
        free_degrees_of_freedom: 0,
        ..residual(0., 0.)
    };
    for (converged, measured, verdict) in [
        (Some(true), Some(residual(0.0005, 0.0001)), Verdict::Pass),
        (Some(true), Some(residual(0.001, 0.)), Verdict::Pass),
        (Some(true), Some(residual(0.0005, 0.0006)), Verdict::Warn),
        (Some(true), Some(residual(0.0011, 0.)), Verdict::Fail),
        (Some(true), Some(residual(0.0011, 1.)), Verdict::Fail),
        (Some(true), Some(residual(f64::NAN, 0.)), Verdict::Fail),
        (Some(true), Some(residual(f64::INFINITY, 0.)), Verdict::Fail),
        (Some(true), Some(residual(0., f64::NAN)), Verdict::Fail),
        (Some(true), Some(residual(-1., 0.)), Verdict::Fail),
        (Some(true), Some(no_free_motion), Verdict::Fail),
        (Some(true), None, Verdict::Warn),
        (Some(false), Some(residual(0., 0.)), Verdict::Fail),
        (Some(false), None, Verdict::Fail),
        (None, Some(residual(0., 0.)), Verdict::Fail),
        (None, None, Verdict::Fail),
    ] {
        let outcome = fea_convergence(&fea_inputs(converged, measured), &FEA_LIMITS);
        assert_eq!(outcome.verdict, verdict, "{converged:?} {measured:?}");
    }
    let invalid = FeaConvergence {
        residual_to_load_max: f64::NAN,
    };
    for measured in [None, Some(residual(0., 0.))] {
        let outcome = fea_convergence(&fea_inputs(Some(true), measured), &invalid);
        assert_eq!(outcome.verdict, Verdict::Fail);
    }
}

#[test]
fn fea_attributes_the_residual_to_isogaze() {
    assert_eq!(FEA_LIMITS.definition().version, 3);
    assert!(
        FEA_LIMITS
            .definition()
            .method
            .contains("that Isogaze computes")
    );
    let outcome = fea_convergence(
        &fea_inputs(Some(true), Some(residual(0.0005, 0.0001))),
        &FEA_LIMITS,
    );
    assert!(outcome.reason.contains("computed by Isogaze"));
    assert!(
        outcome
            .evidence
            .iter()
            .any(|e| e.quantity == "output_rounding_norm" && e.value == Some(0.0001))
    );
}

#[test]
fn the_removed_solver_residual_field_is_refused_by_name() {
    let mut inputs = serde_json::to_value(fea_inputs(Some(true), None)).unwrap();
    inputs["solver"]["residual_force_norm_n"] = json!(0.0001);
    let error = serde_json::from_value::<VerificationInputs>(inputs).unwrap_err();
    assert!(
        error.to_string().contains("residual_force_norm_n"),
        "{error}"
    );
}
