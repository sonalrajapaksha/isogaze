mod support;

use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{CaseDocument, PreparedCase, Template};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn pipe() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/capabilities/laminar-flow-general/circular-pipe-water")
}

fn case() -> serde_json::Value {
    serde_json::from_slice(&fs::read(pipe().join("case.json")).unwrap()).unwrap()
}

fn prepare(case: &serde_json::Value, mesh: &serde_json::Value) -> Result<PreparedCase, String> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("mesh.json");
    fs::write(&path, mesh.to_string()).unwrap();
    let case =
        CaseDocument::parse(case.to_string().as_bytes()).map_err(|error| error.to_string())?;
    PreparedCase::new(case, Some(&path), &CancellationToken::default())
        .map_err(|error| error.to_string())
}

#[test]
fn a_built_pipe_wedge_is_admitted_with_its_edges_on_the_axis() {
    for [axial, radial] in [[20, 6], [40, 12], [80, 24]] {
        let mesh = json!({"version": 1, "pipe_wedge": {
            "radius_m": 0.012, "length_m": 0.6, "axial_cells": axial, "radial_cells": radial
        }});
        prepare(&case(), &mesh).unwrap().admit().unwrap();
    }
}

fn refuses_to_run(case: &[u8], mesh: &Path) -> bool {
    let case = CaseDocument::parse(case).unwrap();
    PreparedCase::new(case, Some(mesh), &CancellationToken::default())
        .map_or(true, |case| case.admit().is_err())
}

#[test]
fn a_solid_with_an_edge_without_length_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("mesh.inp");
    let document = Template::LinearCantilever.document().as_bytes();
    let mut beam = support::beam(1., 0.04, 0.04, 1, 25);
    let refused = |beam: &support::Tets| {
        support::write_deck_mesh(
            beam,
            &path,
            ["root", "tip", "sides"],
            "beam",
            support::end_or_side(1.),
        );
        refuses_to_run(document, &path)
    };
    assert!(!refused(&beam));
    let [first, second, ..] = beam.cells[0];
    beam.points[second] = beam.points[first];
    assert!(refused(&beam));
}

#[test]
fn an_exported_flow_mesh_with_an_edge_without_length_is_refused() {
    let duct = pipe().join("../developed-rectangular-duct-aspect2");
    let case = fs::read(duct.join("case.json")).unwrap();
    let folder = tempfile::tempdir().unwrap();
    for file in fs::read_dir(duct.join("polyMesh")).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), folder.path().join(file.file_name())).unwrap();
    }
    assert!(!refuses_to_run(&case, folder.path()));
    let points = folder.path().join("points");
    let whole = fs::read_to_string(&points).unwrap();
    let collapsed = whole.replacen("\n(0.00125 0 0)\n", "\n(0 0 0)\n", 1);
    assert_ne!(whole, collapsed);
    fs::write(&points, collapsed).unwrap();
    assert!(refuses_to_run(&case, folder.path()));
}

#[test]
fn a_wedge_output_on_an_unknown_region_is_refused() {
    let mut case = case();
    case["outputs"][1]["region"] = json!("drain");
    let mesh = serde_json::from_slice(&fs::read(pipe().join("mesh.json")).unwrap()).unwrap();
    let error = prepare(&case, &mesh).unwrap_err();
    assert!(error.contains("drain"), "{error}");
}
