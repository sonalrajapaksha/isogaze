use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    CaseDocument, Continuation, Docker, Evidence, PreparedCase, Progress, SolveError, SolveGrant,
    Solver, WallTime,
};
use std::{
    num::{NonZeroU32, NonZeroU64},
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
