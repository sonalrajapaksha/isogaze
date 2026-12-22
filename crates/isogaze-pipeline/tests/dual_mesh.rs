use isogaze_pipeline::{CaseDocument, PreparedCase, SolveError};
use std::path::Path;

fn prepare(mesh: &str, regions: &str) -> Result<PreparedCase, SolveError> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase07/dual");
    let document = std::fs::read_to_string(fixtures.join("case.json"))
        .unwrap()
        .replace("[\"fluid\"]", regions);
    PreparedCase::new(
        CaseDocument::parse(document.as_bytes()).unwrap(),
        Some(&fixtures.join(mesh)),
        &Default::default(),
    )
}

fn accepted(mesh: &str) -> bool {
    prepare(mesh, "[\"fluid\"]")
        .unwrap()
        .mesh_failures()
        .unwrap()
        .is_empty()
}

fn refusal(mesh: &str, regions: &str) -> String {
    prepare(mesh, regions).unwrap_err().to_string()
}

fn failed_quantities(mesh: &str) -> Vec<String> {
    match prepare(mesh, "[\"fluid\"]") {
        Err(SolveError::MeshQuality { failures, .. }) => failures
            .into_iter()
            .map(|failure| failure.quantity)
            .collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn inverted_or_misoriented_tetrahedra_fail_the_quality_limits_before_the_dual_is_built() {
    assert!(failed_quantities("folded").contains(&"minimum_volume".into()));
    assert!(failed_quantities("flipped-face").contains(&"maximum_non_orthogonality".into()));
}

#[test]
fn a_cell_centre_behind_its_own_wall_is_refused_with_that_reason() {
    let message = refusal("thin-plate", "[\"fluid\"]");
    assert!(
        message.contains("behind its own boundary face"),
        "{message}"
    );
}

#[test]
fn a_zone_too_thin_for_the_dual_is_refused_with_that_reason() {
    let message = refusal("enclosed-zone", "[\"fluid\", \"probe\"]");
    assert!(message.contains("zone probe"), "{message}");
    assert!(message.contains("too thin"), "{message}");
}

#[test]
fn contact_along_an_edge_is_refused_with_its_position() {
    let message = refusal("shared-edge", "[\"fluid\"]");
    assert!(message.contains("edge from ("), "{message}");
}

#[test]
fn unused_points_contact_at_a_node_and_concave_edges_are_accepted() {
    for mesh in ["unused-point", "shared-node", "concave"] {
        assert!(accepted(mesh), "{mesh}");
    }
}
