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
    use isogaze_pipeline::{Case, SolveLimits};
    use std::path::Path;

    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover(solver, &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            eprintln!("skipping {solver:?} reference: {error}");
            return None;
        }
        Err(error) => panic!("{error}"),
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase06")
        .join(fixture);
    let case = Case::read(&path).unwrap();
    Some(
        docker
            .execute(
                &case.stage().unwrap(),
                &case,
                path.parent().unwrap(),
                SolveLimits::default(),
                &token,
            )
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
    } = result.evidence
    else {
        panic!()
    };
    let expected = 8. * 1000. * 1e-6 * 0.5 * 0.002 / (0.005_f64).powi(2);
    println!(
        "pipe: {pressure_drop_pa} Pa versus {expected} Pa; {:?}",
        result.provenance
    );
    assert!(
        (pressure_drop_pa / expected - 1.).abs()
            < result.provenance.case.reference_relative_tolerance
    );
    assert!(patches[0].outward_flow_m3_s.unwrap() < 0.);
    assert!(patches[1].outward_flow_m3_s.unwrap() > 0.);
    assert!(
        result
            .progress
            .iter()
            .any(|event| matches!(event, Progress::Residual { .. }))
    );
    assert!(result.dataset.fields.iter().any(|field| field.name == "p"));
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
    } = result.evidence
    else {
        panic!()
    };
    let expected = -100. / (3. * 210e9 * (0.04_f64.powi(4) / 12.));
    println!(
        "beam: {tip_displacement_m} m versus {expected} m, root {root_stress_pa} Pa, reaction {root_reaction_n:?}; {:?}",
        result.provenance
    );
    assert!(
        (tip_displacement_m / expected - 1.).abs()
            < result.provenance.case.reference_relative_tolerance
    );
    assert!((root_reaction_n[2] - 100.).abs() < 0.01);
    assert!(root_stress_pa > 0.);
    assert_eq!(result.dataset.fields.len(), 3);
    assert!(
        result
            .progress
            .iter()
            .any(|event| matches!(event, Progress::Step { step: 1 }))
    );
}
