mod support;

use isogaze_verify::{
    BalanceTolerance, CfdBounds, CfdConvergence, CfdMeshLimits, CfdThresholds, ReferenceTolerance,
    ResultIdentity, SolverProvenance, Verdict, VerificationInputs, VerificationRequest,
    VerificationThresholds,
};

#[test]
fn report_records_all_checks_and_preserves_failed_verdict() {
    let mut request = VerificationRequest {
        result: ResultIdentity {
            id: "pipe-001".into(),
            source_sha256: "a".repeat(64),
            source_generation: 3,
        },
        provenance: SolverProvenance {
            case_id: "pipe".into(),
            solver_version: "2412".into(),
        },
        inputs: VerificationInputs::SimpleFoamLaminarDuct(support::cfd()),
        thresholds: VerificationThresholds::SimpleFoamLaminarDuct(CfdThresholds {
            convergence: CfdConvergence {
                initial_residual_max: [("p".into(), 1e-5)].into(),
                monitor_relative_span_max: [("volume_flow".into(), 0.001)].into(),
                monitor_window: 3,
            },
            mesh: CfdMeshLimits {
                minimum_volume_m3: 0.0,
                maximum_non_orthogonality_deg: 65.0,
                maximum_skewness: 4.0,
                maximum_aspect_ratio: 10.0,
            },
            conservation: BalanceTolerance {
                absolute: 1e-9,
                relative: 1e-6,
            },
            bounds: CfdBounds {
                absolute_pressure_max_pa: None,
                temperature_max_k: None,
                velocity_max_m_s: None,
            },
            reference: ReferenceTolerance {
                absolute: 1e-12,
                relative: 0.01,
            },
        }),
    };
    let report = request.run().unwrap();
    assert_eq!(report.verdict, Verdict::Fail);
    assert_eq!(report.result, request.result);
    assert_eq!(report.checks.len(), 6);
    assert_eq!(report.checks[0].id, "cfd.residuals");
    assert_eq!(report.checks[0].thresholds["monitor_window"], 3);
    assert_eq!(
        report.coverage.not_applicable_checks,
        ["cfd.physical-bounds", "cfd.reference-comparison"]
    );
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["verdict"], "fail");
    assert_eq!(
        serde_json::from_value::<isogaze_verify::VerificationReport>(json).unwrap(),
        report
    );
    request.inputs = VerificationInputs::CalculixLinearCantilever(support::fea());
    assert!(request.run().is_err());
}
