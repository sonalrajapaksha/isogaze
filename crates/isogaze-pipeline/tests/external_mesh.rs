mod support;

use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    CaseDocument, Docker, Evidence, MeshJob, MeshQuality, PreparedCase, SolveError, SolveLimits,
    SolveResult, Template,
};
use isogaze_verify::Verdict;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const LIMITS: SolveLimits = SolveLimits {
    wall_time: Duration::from_secs(600),
};

fn mesh_step(request: &str, directory: &Path) -> Option<(PathBuf, MeshQuality)> {
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover_gmsh(&token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            eprintln!("skipping STEP workflow: {error}");
            return None;
        }
        Err(error) => panic!("{error}"),
    };
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase07/mesh");
    let job = MeshJob::read(&fixtures.join(request)).unwrap();
    let mesh = docker
        .mesh(&job.stage().unwrap(), &job, directory, LIMITS, &token)
        .unwrap();
    let export = directory.join("export");
    mesh.export(&export, &[]).unwrap();
    Some((export, mesh.quality))
}

fn reported_metric(result: &SolveResult, check: &str, quantity: &str) -> f64 {
    let check = result
        .verification_report
        .checks
        .iter()
        .find(|record| record.id == check)
        .unwrap();
    check
        .outcome
        .evidence
        .iter()
        .find(|evidence| evidence.quantity == quantity)
        .unwrap()
        .value
        .unwrap()
}

fn solve(document: &str, mesh: &Path) -> Option<SolveResult> {
    let case = PreparedCase::new(
        CaseDocument::parse(document.as_bytes()).unwrap(),
        Some(mesh),
    )
    .unwrap();
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover(case.solver(), &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            eprintln!("skipping {:?} external mesh: {error}", case.solver());
            return None;
        }
        Err(error) => panic!("{error}"),
    };
    let staging = tempfile::tempdir().unwrap();
    let result = docker
        .execute_prepared(
            &case.stage().unwrap(),
            &case,
            staging.path(),
            LIMITS,
            &token,
            |_| {},
        )
        .unwrap();
    println!(
        "{:?}\nsolver {} ms, container peak {:?}\n{}",
        result.evidence,
        result.provenance.solver_wall_ms,
        result.provenance.container_peak_bytes,
        serde_json::to_string_pretty(&result.verification_report.checks).unwrap()
    );
    Some(result)
}

fn verdicts(result: &SolveResult) -> Vec<(&str, Verdict)> {
    result
        .verification_report
        .checks
        .iter()
        .map(|check| (check.id.as_str(), check.outcome.verdict))
        .collect()
}

#[test]
fn full_pipe_on_tetrahedra_matches_hagen_poiseuille() {
    let root = tempfile::tempdir().unwrap();
    let mesh = support::template_pipe_mesh(root.path());
    let Some(result) = solve(Template::LaminarPipe.document(), &mesh) else {
        return;
    };
    let Evidence::Pipe { patches, .. } = &result.evidence else {
        panic!()
    };
    assert_eq!(result.verification_report.verdict, Verdict::Pass);
    let circle = std::f64::consts::PI * 0.005_f64.powi(2) * 0.002;
    for (patch, sign) in patches.iter().zip([-1., 1.]) {
        assert!((sign * patch.outward_flow_m3_s.unwrap() / circle - 1.).abs() < 0.05);
    }
    let residuals = &result.verification_report.checks[0];
    assert!(!residuals.outcome.reason.contains("exempt"));
    for equation in ["Ux", "Uy", "Uz", "p"] {
        assert!(
            residuals
                .outcome
                .evidence
                .iter()
                .any(|e| e.quantity == format!("initial_residual.{equation}"))
        );
    }
}

#[test]
fn quadratic_tetrahedral_cantilever_matches_euler_bernoulli() {
    let root = tempfile::tempdir().unwrap();
    let mesh = support::template_beam_mesh(root.path());
    let Some(result) = solve(Template::LinearCantilever.document(), &mesh) else {
        return;
    };
    for (check, verdict) in verdicts(&result) {
        let expected = if check == "fea.convergence" {
            Verdict::Warn
        } else {
            Verdict::Pass
        };
        assert_eq!(verdict, expected, "{check}");
    }
    let Evidence::Cantilever {
        root_reaction_n, ..
    } = result.evidence
    else {
        panic!()
    };
    assert!((root_reaction_n[2] - 100.).abs() < 0.01);
}

#[test]
fn step_pipe_meshed_by_gmsh_passes_every_check() {
    let root = tempfile::tempdir().unwrap();
    let Some((export, quality)) = mesh_step("pipe.json", root.path()) else {
        return;
    };
    let document = Template::LaminarPipe
        .document()
        .replace("\"length_m\": 0.03", "\"length_m\": 0.1")
        .replace("\"iterations\": 400", "\"iterations\": 200");
    let Some(result) = solve(&document, &export.join("constant/polyMesh")) else {
        return;
    };
    assert_eq!(result.verification_report.verdict, Verdict::Pass);
    let Evidence::Pipe {
        pressure_drop_pa, ..
    } = result.evidence
    else {
        panic!()
    };
    assert!((pressure_drop_pa / 0.064 - 1.).abs() < 0.03);
    let MeshQuality::OpenFoam(quality) = quality else {
        panic!()
    };
    let reported = reported_metric(&result, "cfd.mesh-quality", "maximum_non_orthogonality");
    assert!((quality.maximum_non_orthogonality_deg / reported - 1.).abs() < 1e-4);
}

#[test]
fn step_cantilever_meshed_by_gmsh_meets_the_tetrahedral_limits() {
    let root = tempfile::tempdir().unwrap();
    let Some((export, quality)) = mesh_step("cantilever.json", root.path()) else {
        return;
    };
    let Some(result) = solve(
        Template::LinearCantilever.document(),
        &export.join("mesh.inp"),
    ) else {
        return;
    };
    assert_eq!(result.verification_report.verdict, Verdict::Warn);
    assert!(
        verdicts(&result)
            .into_iter()
            .all(|(check, verdict)| verdict == Verdict::Pass || check == "fea.convergence")
    );
    let MeshQuality::Calculix(quality) = quality else {
        panic!()
    };
    let distortion = reported_metric(&result, "fea.mesh-quality", "maximum_distortion");
    assert!((quality.maximum_distortion - distortion).abs() < 1e-6);
    assert!((0.5..0.75).contains(&distortion));
    let mesh_check = result
        .verification_report
        .checks
        .iter()
        .find(|check| check.id == "fea.mesh-quality")
        .unwrap();
    assert_eq!(mesh_check.thresholds["maximum_distortion"], 0.75);
}

fn rotated(mesh: support::Tets) -> support::Tets {
    support::Tets {
        points: mesh.points.iter().map(|[x, y, z]| [*y, *z, *x]).collect(),
        cells: mesh.cells,
    }
}

fn along_z(length: f64) -> impl Fn([[f64; 3]; 3]) -> usize {
    let classify = support::end_or_side(length);
    move |corners| classify(corners.map(|[x, y, z]| [z, x, y]))
}

#[test]
fn rotated_pipe_with_custom_region_names_passes_every_check() {
    let root = tempfile::tempdir().unwrap();
    let mesh = support::write_poly_mesh(
        &rotated(support::pipe(0.005, 0.03, 4, 24)),
        root.path(),
        ["In-let_1", "Out-let_2", "Pipe-Wall"],
        "Water-1",
        along_z(0.03),
    );
    let document = Template::LaminarPipe
        .document()
        .replace("\"inlet\"", "\"In-let_1\"")
        .replace("\"outlet\"", "\"Out-let_2\"")
        .replace("\"wall\"", "\"Pipe-Wall\"")
        .replace("[\"fluid\"]", "[\"Water-1\"]");
    let Some(result) = solve(&document, &mesh) else {
        return;
    };
    assert_eq!(result.verification_report.verdict, Verdict::Pass);
}

#[test]
fn rotated_cantilever_with_custom_region_names_passes_every_check() {
    let root = tempfile::tempdir().unwrap();
    let mesh = root.path().join("mesh.inp");
    support::write_deck_mesh(
        &rotated(support::beam(1., 0.04, 0.04, 2, 40)),
        &mesh,
        ["Root-Face", "Tip_Face", "Free-1"],
        "Steel-1",
        along_z(1.),
    );
    let document = Template::LinearCantilever
        .document()
        .replace("\"root\"", "\"Root-Face\"")
        .replace("\"tip\"", "\"Tip_Face\"")
        .replace("\"sides\"", "\"Free-1\"")
        .replace("[\"beam\"]", "[\"Steel-1\"]")
        .replace("[0.0, 0.0, -100.0]", "[0.0, 100.0, 0.0]");
    let Some(result) = solve(&document, &mesh) else {
        return;
    };
    assert_eq!(result.verification_report.verdict, Verdict::Warn);
    assert!(
        verdicts(&result)
            .into_iter()
            .all(|(check, verdict)| verdict == Verdict::Pass || check == "fea.convergence")
    );
}
