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
    ..SolveLimits::DEFAULT
};

fn mesh_step(request: &str, directory: &Path) -> Option<(PathBuf, MeshQuality)> {
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover_gmsh(&token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("STEP workflow: {error}"));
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
        &CancellationToken::default(),
    )
    .unwrap();
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover(case.solver(), &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("{:?} external mesh: {error}", case.solver()));
            return None;
        }
        Err(error) => panic!("{error}"),
    };
    let staging = tempfile::tempdir().unwrap();
    let stage = case.stage().unwrap();
    let case = case.admit().unwrap();
    let result = docker
        .solve(&stage, &case, staging.path(), LIMITS, &token, |_| {})
        .unwrap()
        .verify(&case)
        .unwrap();
    println!(
        "{:?}\nsolver {} ms, container peak {:?}\n{}",
        result.solution.evidence,
        result.solution.provenance.solver_wall_ms,
        result.solution.provenance.container_peak_bytes,
        serde_json::to_string_pretty(&result.verification_report.checks).unwrap()
    );
    Some(result)
}

#[test]
fn full_pipe_on_tetrahedra_matches_hagen_poiseuille() {
    let root = tempfile::tempdir().unwrap();
    let mesh = support::template_pipe_mesh(root.path());
    let Some(result) = solve(Template::LaminarPipe.document(), &mesh) else {
        return;
    };
    let Evidence::Pipe { patches, .. } = &result.solution.evidence else {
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
    assert_eq!(result.verification_report.verdict, Verdict::Pass);
    let Evidence::Cantilever {
        root_reaction_n, ..
    } = result.solution.evidence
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
    } = result.solution.evidence
    else {
        panic!()
    };
    assert!((pressure_drop_pa / 0.064 - 1.).abs() < 0.03);
    let MeshQuality::OpenFoam(tetrahedra) = quality else {
        panic!()
    };
    let solved = reported_metric(&result, "cfd.mesh-quality", "minimum_volume");
    assert!(solved > tetrahedra.minimum_volume_m3);
}

fn swept_pipe_error(edges_per_turn: u32) -> Option<f64> {
    let root = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase07/mesh");
    let mut request: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(fixtures.join("pipe-swept.json")).unwrap())
            .unwrap();
    request["edges_per_turn"] = edges_per_turn.into();
    request["maximum_size_m"] =
        (4. * std::f64::consts::PI * 0.005 / f64::from(edges_per_turn)).into();
    request["sweep"]["layers"] = (edges_per_turn * 2 / 5).into();
    std::fs::copy(fixtures.join("pipe.step"), root.path().join("pipe.step")).unwrap();
    let path = root.path().join("request.json");
    std::fs::write(&path, request.to_string()).unwrap();
    let (export, _) = mesh_step(path.to_str().unwrap(), root.path())?;
    solved_pipe_error(&export)
}

fn tetrahedral_pipe_error(size: f64) -> Option<f64> {
    let root = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase07/mesh");
    let mut request: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(fixtures.join("pipe.json")).unwrap())
            .unwrap();
    request["maximum_size_m"] = size.into();
    std::fs::copy(fixtures.join("pipe.step"), root.path().join("pipe.step")).unwrap();
    let path = root.path().join("request.json");
    std::fs::write(&path, request.to_string()).unwrap();
    let (export, _) = mesh_step(path.to_str().unwrap(), root.path())?;
    solved_pipe_error(&export)
}

fn solved_pipe_error(export: &Path) -> Option<f64> {
    let document = Template::LaminarPipe
        .document()
        .replace("\"length_m\": 0.03", "\"length_m\": 0.1");
    let result = solve(&document, &export.join("constant/polyMesh"))?;
    assert_eq!(result.verification_report.verdict, Verdict::Pass);
    let measured = reported_metric(&result, "cfd.reference-comparison", "measured");
    let expected = reported_metric(&result, "cfd.reference-comparison", "expected");
    let declared = reported_metric(&result, "cfd.reference-comparison", "declared_section_area");
    let meshed = reported_metric(&result, "cfd.reference-comparison", "meshed_inlet_area");
    assert!(meshed < declared && meshed > 0.98 * declared);
    Some(measured / expected - 1.)
}

#[test]
fn swept_pipe_error_falls_with_refinement() {
    let (Some(coarse), Some(fine)) = (swept_pipe_error(20), swept_pipe_error(40)) else {
        return;
    };
    println!("20 edges {coarse:e}, 40 edges {fine:e}");
    assert!(fine.abs() < coarse.abs() / 3.);
}

#[test]
fn tetrahedral_pipe_error_falls_with_the_cell_size() {
    let (Some(coarse), Some(fine)) = (
        tetrahedral_pipe_error(0.0012),
        tetrahedral_pipe_error(0.0008),
    ) else {
        return;
    };
    println!("1.2 mm {coarse:e}, 0.8 mm {fine:e}");
    assert!(coarse < 0. && fine < 0.);
    assert!(fine.abs() < 0.65 * coarse.abs());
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
    assert_eq!(result.verification_report.verdict, Verdict::Pass);
    let residual = reported_metric(&result, "fea.convergence", "equilibrium_residual_norm");
    let rounding = reported_metric(&result, "fea.convergence", "output_rounding_norm");
    println!("equilibrium residual {residual:e} N, rounding bound {rounding:e} N");
    assert!(residual + rounding < 0.001);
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
    assert_eq!(result.verification_report.verdict, Verdict::Pass);
}

fn check_verdict(result: &SolveResult, id: &str) -> Verdict {
    let checks = &result.verification_report.checks;
    let check = checks.iter().find(|check| check.id == id);
    check.unwrap().outcome.verdict
}

fn accuracy_verdict(result: &SolveResult) -> Verdict {
    check_verdict(result, "cfd.accuracy-range")
}

#[test]
fn cell_centres_behind_a_wall_turn_a_solved_mesh_check_into_a_warning() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase07/dual");
    let document = std::fs::read_to_string(fixtures.join("case.json")).unwrap();
    for (mesh, faces) in [("gmsh-step", 7.), ("thin-plate", 25.)] {
        let Some(result) = solve(&document, &fixtures.join(mesh)) else {
            return;
        };
        assert_eq!(check_verdict(&result, "cfd.residuals"), Verdict::Pass);
        assert_eq!(check_verdict(&result, "cfd.mesh-quality"), Verdict::Warn);
        assert_eq!(result.verification_report.verdict, Verdict::Warn);
        assert_eq!(
            reported_metric(
                &result,
                "cfd.mesh-quality",
                "boundary_faces_with_centre_behind"
            ),
            faces
        );
    }
}

fn without_reference(speed_m_s: f64) -> String {
    let mut document: serde_json::Value =
        serde_json::from_str(Template::LaminarPipe.document()).unwrap();
    document.as_object_mut().unwrap().remove("reference");
    document["boundaries"][0]["mean_velocity_m_s"] = speed_m_s.into();
    document.to_string()
}

#[test]
fn a_tetrahedral_flow_without_a_reference_warns_on_a_mesh_coarser_than_shown() {
    let root = tempfile::tempdir().unwrap();
    let mesh = support::template_pipe_mesh(root.path());
    let Some(result) = solve(&without_reference(0.02), &mesh) else {
        return;
    };
    assert_eq!(accuracy_verdict(&result), Verdict::Warn);
    assert_eq!(result.verification_report.verdict, Verdict::Warn);
}

#[test]
fn a_swept_flow_without_a_reference_passes_inside_the_shown_range() {
    let root = tempfile::tempdir().unwrap();
    let Some((export, _)) = mesh_step("pipe-swept.json", root.path()) else {
        return;
    };
    let Some(result) = solve(&without_reference(0.002), &export.join("constant/polyMesh")) else {
        return;
    };
    assert_eq!(accuracy_verdict(&result), Verdict::Pass);
    assert_eq!(result.verification_report.verdict, Verdict::Pass);
}

#[test]
fn tightening_accuracy_rechecks_mesh_resolution_on_a_stored_solution() {
    for folder in [
        "natural-convection/de-vahl-davis-cavity-ra1e3",
        "laminar-flow-general/developed-rectangular-duct-aspect1",
    ] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/capabilities")
            .join(folder);
        let mesh = root.join("polyMesh");
        let original = std::fs::read_to_string(root.join("case.json")).unwrap();
        let Some(run) = solve(&original, &mesh) else {
            return;
        };
        let verdict = |report: &isogaze_verify::VerificationReport| {
            report
                .checks
                .iter()
                .find(|item| item.id == "flow.mesh-resolution")
                .unwrap()
                .outcome
                .verdict
        };
        assert_eq!(
            verdict(&run.verification_report),
            isogaze_verify::Verdict::Pass
        );
        let mut requested: serde_json::Value = serde_json::from_str(&original).unwrap();
        requested["outputs"][0]["relative_accuracy"] = serde_json::json!(0.0001);
        let updated = PreparedCase::new(
            CaseDocument::parse(&serde_json::to_vec(&requested).unwrap()).unwrap(),
            Some(&mesh),
            &CancellationToken::default(),
        )
        .unwrap()
        .admit()
        .unwrap();
        let checked = run.solution.verify(&updated).unwrap();
        let settled = checked
            .verification_report
            .checks
            .iter()
            .find(|check| check.id == "flow.output-settled")
            .unwrap();
        assert_eq!(
            settled.outcome.evidence[1].value,
            Some(0.0001 / 4.0),
            "{folder}"
        );
        assert_eq!(
            verdict(&checked.verification_report),
            isogaze_verify::Verdict::Warn,
            "{folder}"
        );
    }
}
