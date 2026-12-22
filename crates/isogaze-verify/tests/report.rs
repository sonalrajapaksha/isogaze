mod support;

use isogaze_verify::{
    CfdBounds, CfdConvergence, CfdMeshLimits, CfdThresholds, FeaBounds, FeaConvergence, FeaInputs,
    FeaMeshLimits, FeaMeshQuality, FeaThresholds, ForceBalanceTolerance, MassBalanceTolerance,
    MeshQualityOverride, ReferenceTolerance, ReportError, ResultIdentity, SolverProvenance,
    Verdict, VerificationInputs, VerificationRequest, VerificationThresholds,
};

#[test]
fn report_records_all_checks_and_preserves_failed_verdict() {
    let mut request = VerificationRequest {
        result: ResultIdentity {
            id: "pipe-001".into(),
            source_sha256: "a".repeat(64),
            source_generation: 3,
            supporting_sha256: Default::default(),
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
            conservation: MassBalanceTolerance {
                declared_inflow_kg_s: 1.0,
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
    assert_eq!(report.checks.len(), 7);
    assert_eq!(report.checks[6].id, "cfd.accuracy-range");
    assert_eq!(report.checks[6].outcome.verdict, Verdict::Warn);
    report.validate().unwrap();
    let mut unguarded = report.clone();
    unguarded.checks.pop();
    assert!(unguarded.validate().is_err());
    unguarded.checks[5].outcome.verdict = Verdict::Pass;
    unguarded.validate().unwrap();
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

#[test]
fn an_engineer_override_is_shown_and_leaves_the_mesh_check_failed() {
    let mesh = |maximum_distortion| FeaMeshQuality {
        minimum_scaled_jacobian: 0.8,
        maximum_aspect_ratio: 2.,
        maximum_distortion,
    };
    let limits = FeaMeshLimits {
        minimum_scaled_jacobian: 0.2,
        maximum_aspect_ratio: 20.0,
        maximum_distortion: 0.75,
    };
    let report = |mesh| {
        VerificationRequest {
            result: ResultIdentity {
                id: "beam-001".into(),
                source_sha256: "a".repeat(64),
                source_generation: 1,
                supporting_sha256: Default::default(),
            },
            provenance: SolverProvenance {
                case_id: "beam".into(),
                solver_version: "2.23".into(),
            },
            inputs: VerificationInputs::CalculixLinearCantilever(FeaInputs {
                mesh: Some(mesh),
                ..support::fea()
            }),
            thresholds: VerificationThresholds::CalculixLinearCantilever(FeaThresholds {
                convergence: FeaConvergence {
                    residual_to_load_max: 1e-5,
                },
                mesh: limits,
                conservation: ForceBalanceTolerance { relative: 1e-6 },
                bounds: FeaBounds {
                    maximum_displacement_ratio: 0.1,
                },
                reference: ReferenceTolerance {
                    absolute: 1e-12,
                    relative: 0.01,
                },
            }),
        }
        .run()
        .unwrap()
    };
    let accepted = MeshQualityOverride {
        engineer: "A. Engineer".into(),
        reason: "The distorted element is far from the root".into(),
        recorded_at: "2026-12-22T10:00:00Z".into(),
        mesh_sha256: "b".repeat(64),
        failures: limits.failures(&mesh(0.9)),
    };
    assert_eq!(accepted.failures.len(), 1);
    assert_eq!(
        accepted.failures[0].to_string(),
        "maximum_distortion is 9.0000e-1 against a limit of 0.75"
    );

    let shown = report(mesh(0.9))
        .with_mesh_quality_override(accepted.clone())
        .unwrap();
    assert_eq!(shown.verdict, Verdict::Fail);
    assert_eq!(shown.checks[1].id, "fea.mesh-quality");
    assert_eq!(shown.checks[1].outcome.verdict, Verdict::Fail);
    assert_eq!(shown.mesh_quality_override.as_ref(), Some(&accepted));
    let limitation = shown.coverage.limitations.last().unwrap();
    assert!(limitation.contains("A. Engineer") && limitation.contains("far from the root"));
    shown.validate().unwrap();

    assert!(matches!(
        report(mesh(0.1)).with_mesh_quality_override(accepted.clone()),
        Err(ReportError::UnneededOverride)
    ));
    let mut attached = report(mesh(0.1));
    attached.mesh_quality_override = Some(accepted);
    assert!(attached.validate().is_err());
}

#[test]
fn solver_report_without_the_force_table_digest_is_refused() {
    let mut request = VerificationRequest {
        result: ResultIdentity {
            id: "beam-001".into(),
            source_sha256: "a".repeat(64),
            source_generation: 1,
            supporting_sha256: Default::default(),
        },
        provenance: SolverProvenance {
            case_id: "beam".into(),
            solver_version: "2.23".into(),
        },
        inputs: VerificationInputs::CalculixLinearCantilever(support::fea()),
        thresholds: VerificationThresholds::CalculixLinearCantilever(FeaThresholds {
            convergence: FeaConvergence {
                residual_to_load_max: 1e-5,
            },
            mesh: FeaMeshLimits {
                minimum_scaled_jacobian: 0.2,
                maximum_aspect_ratio: 20.0,
                maximum_distortion: 0.5,
            },
            conservation: ForceBalanceTolerance { relative: 1e-4 },
            bounds: FeaBounds {
                maximum_displacement_ratio: 0.01,
            },
            reference: ReferenceTolerance {
                absolute: 1e-12,
                relative: 0.03,
            },
        }),
    };
    let older = request.run().unwrap();
    older.validate().unwrap();
    assert!(matches!(
        older.validate_solver_report(),
        Err(ReportError::MissingSourceDigest("beam.dat"))
    ));

    request
        .result
        .supporting_sha256
        .insert("beam.dat".into(), "b".repeat(64));
    request.run().unwrap().validate_solver_report().unwrap();

    request
        .result
        .supporting_sha256
        .insert("beam.dat".into(), "not a digest".into());
    assert!(matches!(request.run(), Err(ReportError::InvalidIdentity)));
}
