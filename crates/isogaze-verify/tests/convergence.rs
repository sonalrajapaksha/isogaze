use isogaze_verify::{
    CfdConvergence, FeaConvergence, SolverLogSummary, Verdict, VerificationInputs, cfd_convergence,
    fea_convergence,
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
                residual_force_max_n: 0.01,
            },
        )
        .verdict,
        Verdict::NotApplicable
    );
}

#[test]
fn fea_requires_solver_completion_and_small_force_residual() {
    let mut inputs: VerificationInputs = serde_json::from_value(json!({
        "kind": "calculix-linear-cantilever",
        "solver": {"converged": true, "residual_force_norm_n": 0.001},
        "mesh": null,
        "reactions": [],
        "applied_loads": [],
        "load_regions": [],
        "constraint_regions": [],
        "rigid_body_modes_constrained": null,
        "beam_length_m": 1.0,
        "fields": [],
        "reference": null
    }))
    .unwrap();
    let limits = FeaConvergence {
        residual_force_max_n: 0.01,
    };
    assert_eq!(fea_convergence(&inputs, &limits).verdict, Verdict::Pass);
    let VerificationInputs::CalculixLinearCantilever(data) = &mut inputs else {
        unreachable!()
    };
    data.solver = SolverLogSummary {
        converged: Some(false),
        residual_force_norm_n: Some(0.001),
    };
    assert_eq!(fea_convergence(&inputs, &limits).verdict, Verdict::Fail);
    let VerificationInputs::CalculixLinearCantilever(data) = &mut inputs else {
        unreachable!()
    };
    data.solver = SolverLogSummary {
        converged: Some(true),
        residual_force_norm_n: Some(0.1),
    };
    assert_eq!(fea_convergence(&inputs, &limits).verdict, Verdict::Fail);

    for (converged, verdict) in [
        (Some(true), Verdict::Warn),
        (Some(false), Verdict::Fail),
        (None, Verdict::Fail),
    ] {
        let VerificationInputs::CalculixLinearCantilever(data) = &mut inputs else {
            unreachable!()
        };
        data.solver = SolverLogSummary {
            converged,
            residual_force_norm_n: None,
        };
        assert_eq!(fea_convergence(&inputs, &limits).verdict, verdict);
    }
}
