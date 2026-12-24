use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{Docker, SolveError, Solver};

#[test]
fn missing_runtime_is_typed_unavailable() {
    let root = tempfile::tempdir().unwrap();
    let docker = Docker::new(root.path().join("absent"), root.path().join("socket"));
    let error = docker
        .discover(Solver::OpenFoam, &CancellationToken::default())
        .unwrap_err();
    assert!(matches!(error, SolveError::Unavailable(_)));
}

fn reference(solver: Solver, fixture: &str) -> Option<isogaze_pipeline::SolveResult> {
    use isogaze_pipeline::{Case, PreparedCase, SolveLimits};
    use std::path::Path;

    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover(solver, &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("{solver:?} reference: {error}"));
            return None;
        }
        Err(error) => panic!("{error}"),
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase06")
        .join(fixture);
    let case = Case::read(&path).unwrap();
    let stage = case.stage().unwrap();
    let case = PreparedCase::structured(case).unwrap().admit().unwrap();
    Some(
        docker
            .solve(
                &stage,
                &case,
                path.parent().unwrap(),
                SolveLimits::default(),
                &token,
                |_| {},
            )
            .unwrap()
            .verify(&case)
            .unwrap(),
    )
}

#[test]
fn openfoam_pipe_matches_hagen_poiseuille() {
    use isogaze_pipeline::{Evidence, Progress};
    let Some(result) = reference(Solver::OpenFoam, "pipe.json") else {
        return;
    };
    let Evidence::Pipe {
        pressure_drop_pa,
        patches,
        ..
    } = result.solution.evidence
    else {
        panic!()
    };
    let expected = 8. * 1000. * 1e-6 * 0.5 * 0.002 / (0.005_f64).powi(2);
    println!(
        "pipe: {pressure_drop_pa} Pa versus {expected} Pa; {:?}",
        result.solution.provenance
    );
    assert!(
        (pressure_drop_pa / expected - 1.).abs()
            < result
                .solution
                .provenance
                .case
                .reference_relative_tolerance()
                .unwrap()
    );
    assert!(patches[0].outward_flow_m3_s.unwrap() < 0.);
    assert!(patches[1].outward_flow_m3_s.unwrap() > 0.);
    assert!(
        result
            .solution
            .progress
            .iter()
            .any(|event| matches!(event, Progress::Residual { .. }))
    );
    assert!(
        result
            .solution
            .dataset
            .fields
            .iter()
            .any(|field| field.name == "p")
    );
}

#[test]
fn calculix_cantilever_matches_euler_bernoulli() {
    use isogaze_pipeline::{Evidence, Progress};
    let Some(result) = reference(Solver::Calculix, "cantilever.json") else {
        return;
    };
    let Evidence::Cantilever {
        tip_displacement_m,
        root_reaction_n,
        root_stress_pa,
    } = result.solution.evidence
    else {
        panic!()
    };
    let expected = -100. / (3. * 210e9 * (0.04_f64.powi(4) / 12.));
    println!(
        "beam: {tip_displacement_m} m versus {expected} m, root {root_stress_pa} Pa, reaction {root_reaction_n:?}; {:?}",
        result.solution.provenance
    );
    assert!(
        (tip_displacement_m / expected - 1.).abs()
            < result
                .solution
                .provenance
                .case
                .reference_relative_tolerance()
                .unwrap()
    );
    assert!((root_reaction_n[2] - 100.).abs() < 0.01);
    assert!(root_stress_pa > 0.);
    assert_eq!(result.solution.dataset.fields.len(), 3);
    assert_eq!(
        result.verification_report.verdict,
        isogaze_verify::Verdict::Pass
    );
    assert!(
        result
            .solution
            .progress
            .iter()
            .any(|event| matches!(event, Progress::Step { step: 1 }))
    );
}

#[cfg(unix)]
#[test]
fn discovery_accepts_a_slow_pinned_image_and_rejects_the_wrong_platform() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("docker");
    let socket = root.path().join("socket");
    fs::write(&socket, []).unwrap();
    let runtime = Docker::new(executable.clone(), socket);
    let platform = if cfg!(target_arch = "aarch64") {
        "linux/arm64"
    } else {
        "linux/amd64"
    };

    let configure = |reported: &str, delay: &str| {
        fs::write(
            &executable,
            format!(
                "#!/bin/sh\nshift 4\ntest \"$1 $2\" = 'image inspect' || exit 1\ncase \"${{4}}\" in '{{{{.Id}}}}'|'{{{{.Os}}}}/{{{{.Architecture}}}}') ;; *) exit 1 ;; esac\ntest \"${{5}}\" = '{}' || exit 1\n/bin/sleep {delay}\nprintf '%s\\n' '{reported}'\n",
                Solver::OpenFoam.image(),
            ),
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    };

    configure(platform, "2.2");
    assert_eq!(
        runtime
            .discover(Solver::OpenFoam, &CancellationToken::default())
            .unwrap(),
        Solver::OpenFoam.version()
    );

    configure("linux/s390x", "0");
    let error = runtime
        .discover(Solver::OpenFoam, &CancellationToken::default())
        .unwrap_err();
    assert!(
        matches!(error, SolveError::Unsupported(message) if message.contains(platform) && message.contains("linux/s390x"))
    );
}

#[cfg(unix)]
#[test]
fn slow_container_creation_and_removal_still_report_the_solver_failure() {
    use isogaze_pipeline::{Case, PreparedCase, SolveLimits};
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("docker");
    let socket = root.path().join("socket");
    fs::write(&socket, []).unwrap();
    fs::write(
        &executable,
        "#!/bin/sh\nshift 4\ncase \"$1\" in\nimage) echo linux/amd64 ;;\ncreate|rm) /bin/sleep 2.2 ;;\nstart) echo '*ERROR deliberate solver failure'; exit 1 ;;\nesac\n",
    )
    .unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06");
    let case = Case::read(&fixtures.join("cantilever.json")).unwrap();

    let error = Docker::new(executable, socket)
        .solve(
            &case.stage().unwrap(),
            &PreparedCase::structured(case.clone())
                .unwrap()
                .admit()
                .unwrap(),
            root.path(),
            SolveLimits::default(),
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap_err();

    assert!(
        matches!(&error, SolveError::Failed(message) if message.contains("deliberate solver failure")),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn a_container_that_docker_could_not_remove_is_recovered_later() {
    use isogaze_pipeline::{Case, PreparedCase, SolveLimits};
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("docker");
    let work = root.path().join("work");
    fs::create_dir(&work).unwrap();
    let install = |creation: &str, removal: &str| {
        fs::write(
            &executable,
            format!(
                "#!/bin/sh\nshift 4\ncase \"$1\" in\nimage) echo linux/amd64 ;;\ncreate) {creation} ;;\nrm) {removal} ;;\nesac\n"
            ),
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    };
    let socket = root.path().join("socket");
    fs::write(&socket, []).unwrap();
    let docker = Docker::new(executable.clone(), socket);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06");
    let case = Case::read(&fixtures.join("cantilever.json")).unwrap();

    let stopped = "echo 'daemon stopped' >&2; exit 1";
    for (creation, cause) in [
        ("exit 0", ""),
        ("echo 'lost reply' >&2; exit 1", "lost reply"),
    ] {
        install(creation, stopped);
        let error = docker
            .solve(
                &case.stage().unwrap(),
                &PreparedCase::structured(case.clone())
                    .unwrap()
                    .admit()
                    .unwrap(),
                &work,
                SolveLimits::default(),
                &CancellationToken::default(),
                |_| {},
            )
            .unwrap_err()
            .to_string();
        assert!(error.contains("daemon stopped"), "{error}");
        assert!(error.contains(cause), "{error}");
        assert_eq!(fs::read_dir(&work).unwrap().count(), 1);
        assert!(docker.recover_orphaned_staging(&work).is_err());

        install("exit 0", "exit 0");
        let recovered = docker.recover_orphaned_staging(&work).unwrap();
        assert_eq!(recovered.len(), 1);
        assert!(recovered[0].container_removed);
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
    }
}
