mod support;

use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    CaseDocument, Docker, Evidence, PreparedCase, SolveError, SolveLimits, SolveResult, Template,
};
use isogaze_verify::Verdict;
use std::path::Path;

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
            SolveLimits::default(),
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
