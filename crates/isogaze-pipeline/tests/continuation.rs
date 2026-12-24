use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    AdmittedCase, AnalysisEvidence, CaseDocument, Continuation, Docker, Evidence, GeneralEvidence,
    PreparedCase, Progress, Solution, SolveError, SolveGrant, Solver, WallTime,
};
use serde_json::json;
use std::{
    num::{NonZeroU32, NonZeroU64},
    path::Path,
    time::Instant,
};

const RELATIVE_TOLERANCE: f64 = 1e-4;
const ABSOLUTE_TOLERANCE: f64 = 1e-7;

#[test]
fn infeasible_memory_grant_reports_the_host_limit() {
    let limits = SolveGrant {
        memory_bytes: NonZeroU64::MAX,
        ..SolveGrant::default()
    }
    .limits(WallTime::DEFAULT);
    let root = tempfile::tempdir().unwrap();
    let error = limits.validate_host(root.path()).unwrap_err();
    assert!(
        matches!(&error, SolveError::Budget(reason) if reason.contains("memory") && reason.contains("host"))
    );
}

#[test]
fn openfoam_continues_at_larger_limits() {
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover(Solver::OpenFoam, &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("OpenFOAM continuation: {error}"));
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let case = include_str!("../../../fixtures/phase06/pipe.json")
        .replace("\"iterations\": 400", "\"iterations\": 2000");
    let case = CaseDocument::parse(case.as_bytes()).unwrap();
    let case = PreparedCase::new(case, None, &token)
        .unwrap()
        .admit()
        .unwrap();
    let stage = case.case().stage().unwrap();
    let limits = SolveGrant {
        cores: NonZeroU32::new(2).unwrap(),
        memory_bytes: NonZeroU64::new(512 * 1024 * 1024).unwrap(),
        disk_bytes: NonZeroU64::new(128 * 1024 * 1024).unwrap(),
    }
    .limits(WallTime::from_seconds(3601).unwrap());
    let root = tempfile::tempdir().unwrap();
    let baseline = docker
        .solve(&stage, &case, root.path(), limits, &token, |_| {})
        .unwrap();
    let checkpoint = root.path().join("pipe-checkpoint");
    let interrupted = CancellationToken::default();
    let trigger = interrupted.clone();
    let mut cancelled_at = None;
    let result = docker.solve_continuing(
        &stage,
        &case,
        root.path(),
        limits,
        &interrupted,
        Continuation { save: Some(&checkpoint), resume: None },
        |event| {
            if matches!(event, Progress::Iteration { iteration } | Progress::Residual { iteration, .. } if iteration >= 600) {
                cancelled_at.get_or_insert_with(Instant::now);
                trigger.cancel();
            }
        },
    );
    assert!(
        matches!(&result, Err(SolveError::Interrupted { cause, .. }) if matches!(**cause, SolveError::Cancelled)),
        "{result:?}"
    );
    let cancellation_ms = cancelled_at.unwrap().elapsed().as_millis();
    assert!(
        cancellation_ms <= 5000,
        "cancel and checkpoint took {cancellation_ms} ms"
    );
    assert!(checkpoint.join("checkpoint.json").is_file(), "{result:?}");
    let resumed = docker
        .solve_continuing(
            &stage,
            &case,
            root.path(),
            limits,
            &token,
            Continuation {
                save: None,
                resume: Some(&checkpoint),
            },
            |_| {},
        )
        .unwrap();
    let source = resumed.provenance.continuation.as_ref().unwrap();
    assert_ne!(source.from.run_id, source.run_id);
    assert!(source.from.completed >= 100);
    assert_eq!(resumed.provenance.cpu_cores, 2);
    assert_eq!(
        resumed.provenance.container_memory_limit_bytes,
        512 * 1024 * 1024
    );
    assert_eq!(resumed.provenance.staging_limit_bytes, 128 * 1024 * 1024);
    assert_eq!(resumed.provenance.wall_time_limit_ms, 3_601_000);
    let (
        Evidence::Pipe {
            pressure_drop_pa: full_drop,
            ..
        },
        Evidence::Pipe {
            pressure_drop_pa: resumed_drop,
            ..
        },
    ) = (&baseline.evidence, &resumed.evidence)
    else {
        panic!("expected pressure drops");
    };
    let mut greatest_scaled_difference: f64 = 0.0;
    assert_close(*full_drop, *resumed_drop);
    assert_eq!(baseline.dataset.points, resumed.dataset.points);
    assert_eq!(baseline.dataset.cells, resumed.dataset.cells);
    for field in baseline.dataset.fields.iter() {
        let actual = resumed
            .dataset
            .fields
            .iter()
            .find(|actual| actual.name == field.name && actual.association == field.association)
            .unwrap();
        assert_eq!(field.values.len(), actual.values.len());
        for index in 0..field.values.len() {
            let expected = field.values.value_f64(index).unwrap();
            let observed = actual.values.value_f64(index).unwrap();
            assert_close(expected, observed);
            greatest_scaled_difference = greatest_scaled_difference.max(
                (observed - expected).abs()
                    / (ABSOLUTE_TOLERANCE + RELATIVE_TOLERANCE * expected.abs()),
            );
        }
    }
    println!(
        "checkpoint iteration {}, cancel and save {cancellation_ms} ms, pressure drops {full_drop:.9} and {resumed_drop:.9} Pa, max fraction of field tolerance {greatest_scaled_difference:.6}, baseline {} ms, resumed {} ms, baseline peak {:?} bytes, resumed peak {:?} bytes",
        source.from.completed,
        baseline.provenance.solver_wall_ms,
        resumed.provenance.solver_wall_ms,
        baseline.provenance.container_peak_bytes,
        resumed.provenance.container_peak_bytes
    );
}

fn assert_close(expected: f64, observed: f64) {
    let allowed = ABSOLUTE_TOLERANCE + expected.abs() * RELATIVE_TOLERANCE;
    assert!(
        (expected - observed).abs() <= allowed,
        "expected {expected}, observed {observed}, allowed {allowed}"
    );
}

fn bent_in_three_steps() -> CaseDocument {
    let step = |name: &str, after: Option<&str>, force_n: f64| {
        let mut step = json!({
            "name": name, "analysis": "static", "displacement": "large",
            "increments": {"first": 0.05, "smallest": 0.001, "largest": 0.05, "limit": 100},
            "conditions": [
                {"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]},
                {"region": "tip", "condition": "surface_force", "force_n": [0.0, 0.0, force_n]}
            ]
        });
        if let Some(after) = after {
            step["after"] = after.into();
        }
        step
    };
    let case = json!({
        "version": 3, "intent": "Bend a strip in three steps.",
        "materials": [{"name": "steel",
            "elastic": {"young_modulus_pa": 2e11, "poisson_ratio": 0.3}}],
        "bodies": [{"name": "strip", "regions": ["body"], "material": "steel"}],
        "steps": [
            step("light", None, 100.0),
            step("medium", Some("light"), 200.0),
            step("heavy", Some("medium"), 300.0)
        ],
        "outputs": (["light", "medium", "heavy"].map(|name| json!({
            "name": name, "step": name, "quantity": "displacement", "region": "tip",
            "statistic": "mean", "component": "z", "relative_accuracy": 0.02
        })))
    });
    CaseDocument::parse(case.to_string().as_bytes()).unwrap()
}

#[test]
fn calculix_continues_with_the_results_of_the_earlier_steps() {
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover(Solver::Calculix, &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("CalculiX continuation: {error}"));
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.json");
    let block = json!({"version": 1, "block": {
        "origin_m": [0.0, 0.0, 0.0], "size_m": [0.2, 0.02, 0.005], "divisions": [16, 2],
        "layers": [{"name": "body", "divisions": 2}], "element": "hexahedron20",
        "faces": {"x_min": "root", "x_max": "tip"}
    }});
    std::fs::write(&mesh, block.to_string()).unwrap();
    let case = PreparedCase::new(bent_in_three_steps(), Some(&mesh), &token)
        .unwrap()
        .admit()
        .unwrap();
    let stage = case.case().stage().unwrap();
    let limits = SolveGrant::default().limits(WallTime::DEFAULT);
    let first = root.path().join("first-checkpoint");
    let second = root.path().join("second-checkpoint");
    let interrupt_in_step = |interrupted_step, continuation| {
        interrupt(
            &docker,
            &case,
            root.path(),
            continuation,
            |event| matches!(event, Progress::Step { step } if *step >= interrupted_step),
        );
    };
    interrupt_in_step(
        2,
        Continuation {
            save: Some(&first),
            resume: None,
        },
    );
    interrupt_in_step(
        3,
        Continuation {
            save: Some(&second),
            resume: Some(&first),
        },
    );
    let resumed = docker
        .solve_continuing(
            &stage,
            &case,
            root.path(),
            limits,
            &token,
            Continuation {
                save: None,
                resume: Some(&second),
            },
            |_| {},
        )
        .unwrap();
    let whole = docker
        .solve(&stage, &case, root.path(), limits, &token, |_| {})
        .unwrap();
    let source = resumed.provenance.continuation.as_ref().unwrap();
    assert_eq!(source.from.completed, 2);
    let (Evidence::General(whole_found), Evidence::General(resumed_found)) =
        (&whole.evidence, &resumed.evidence)
    else {
        panic!("a version 3 case has general evidence");
    };
    assert_eq!(whole_found.outputs.len(), 3);
    for (name, output) in &whole_found.outputs {
        assert_close(output.value, resumed_found.outputs[name].value);
    }
    let increments = |found: &GeneralEvidence| match &found.details {
        AnalysisEvidence::Nonlinear(found) => found
            .steps
            .iter()
            .map(|step| step.increments)
            .collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(increments(whole_found), increments(resumed_found));
    for (expected, observed) in whole
        .dataset
        .fields
        .iter()
        .zip(resumed.dataset.fields.iter())
    {
        assert_eq!(expected.name, observed.name);
        for index in 0..expected.values.len() {
            assert_close(
                expected.values.value_f64(index).unwrap(),
                observed.values.value_f64(index).unwrap(),
            );
        }
    }
    let verdict = |solution: Solution| {
        let report = solution.verify(&case).unwrap().verification_report;
        report
            .checks
            .iter()
            .map(|check| (check.id.clone(), check.outcome.verdict))
            .collect::<Vec<_>>()
    };
    assert_eq!(verdict(whole), verdict(resumed));
}

fn interrupt(
    docker: &Docker,
    case: &AdmittedCase,
    staging: &Path,
    continuation: Continuation,
    is_reached: impl Fn(&Progress) -> bool + Sync,
) {
    let interrupted = CancellationToken::default();
    let trigger = interrupted.clone();
    let result = docker.solve_continuing(
        &case.case().stage().unwrap(),
        case,
        staging,
        SolveGrant::default().limits(WallTime::DEFAULT),
        &interrupted,
        continuation,
        |event| {
            if is_reached(&event) {
                trigger.cancel();
            }
        },
    );
    assert!(
        matches!(&result, Err(SolveError::Interrupted { cause, .. }) if matches!(**cause, SolveError::Cancelled)),
        "{result:?}"
    );
    let saved = continuation.save.unwrap().join("checkpoint.json");
    assert!(saved.is_file(), "{result:?}");
}

fn water_in_an_annulus() -> CaseDocument {
    let case = json!({
        "version": 3, "intent": "Find the pressure loss of water in an annulus.",
        "materials": [{"name": "water", "density_kg_m3": 998.0,
            "fluid": {"kinematic_viscosity_m2_s": 1e-6}}],
        "bodies": [{"name": "fluid", "regions": ["fluid"], "material": "water"}],
        "steps": [{"name": "flow", "analysis": "steady_flow", "conditions": [
            {"region": "inlet", "condition": "velocity_inlet",
             "mean_velocity_m_s": 0.01, "profile": "uniform"},
            {"region": "outlet", "condition": "pressure_outlet", "gauge_pressure_pa": 0.0},
            {"region": "inner", "condition": "no_slip_wall"},
            {"region": "outer", "condition": "no_slip_wall"}
        ]}],
        "outputs": [{"name": "loss", "quantity": "pressure_drop",
            "from": "inlet", "to": "outlet", "relative_accuracy": 0.02}],
        "engine": {"open_foam": {"iterations": 800, "non_orthogonal_correctors": 0,
            "pressure_relaxation": 0.3, "velocity_relaxation": 0.7}}
    });
    CaseDocument::parse(case.to_string().as_bytes()).unwrap()
}

#[test]
fn a_late_continued_flow_keeps_the_samples_of_its_last_quarter() {
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover(Solver::OpenFoam, &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("OpenFOAM samples: {error}"));
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.json");
    let annulus = json!({"version": 1, "annulus": {
        "inner_radius_m": 0.01, "outer_radius_m": 0.025, "length_m": 0.1, "divisions": [12, 32, 10]
    }});
    std::fs::write(&mesh, annulus.to_string()).unwrap();
    let case = PreparedCase::new(water_in_an_annulus(), Some(&mesh), &token)
        .unwrap()
        .admit()
        .unwrap();
    let limits = SolveGrant::default().limits(WallTime::DEFAULT);
    let first = root.path().join("first-checkpoint");
    let second = root.path().join("second-checkpoint");
    for (reached, continuation) in [
        (
            650,
            Continuation {
                save: Some(&first),
                resume: None,
            },
        ),
        (
            730,
            Continuation {
                save: Some(&second),
                resume: Some(&first),
            },
        ),
    ] {
        interrupt(
            &docker,
            &case,
            root.path(),
            continuation,
            |event| matches!(event, Progress::Iteration { iteration } if *iteration >= reached),
        );
    }
    let stage = case.case().stage().unwrap();
    let solve = |continuation| {
        docker
            .solve_continuing(
                &stage,
                &case,
                root.path(),
                limits,
                &token,
                continuation,
                |_| {},
            )
            .unwrap()
    };
    let resumed = solve(Continuation {
        save: None,
        resume: Some(&second),
    });
    let whole = solve(Continuation::default());
    assert!(
        resumed
            .provenance
            .continuation
            .as_ref()
            .unwrap()
            .from
            .completed
            > 700
    );
    let history = |solution: &Solution| match &solution.evidence {
        Evidence::General(GeneralEvidence {
            details: AnalysisEvidence::Flow { output_history, .. },
            ..
        }) => output_history["loss"].clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(history(&whole).len(), 5);
    assert_eq!(history(&resumed).len(), 5);
    for (expected, observed) in history(&whole).into_iter().zip(history(&resumed)) {
        assert_close(expected, observed);
    }
    let settled = |solution: Solution| {
        let report = solution.verify(&case).unwrap().verification_report;
        let check = report
            .checks
            .iter()
            .find(|check| check.id == "flow.output-settled");
        check.unwrap().outcome.verdict
    };
    assert_eq!(settled(whole), isogaze_verify::Verdict::Pass);
    assert_eq!(settled(resumed), isogaze_verify::Verdict::Pass);
}
