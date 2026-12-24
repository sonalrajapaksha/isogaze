use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    ContactKind, ContactModel, ContactSearch, Docker, FaceId, FaceOrigins, FluidRefusal,
    FluidRequest, GeometryDocument, MeshJob, MeshRequest, Pipeline, PipelineDocument, Region,
    RegionDocument, SolveError, SolveLimits, StageStore,
};
use serde_json::json;
use std::{
    f64::consts::PI,
    fs,
    path::{Path, PathBuf},
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase13/regions")
        .join(name)
}

fn shape(name: &str) -> GeometryDocument {
    GeometryDocument::read(&fixture(&format!("{name}.geometry.json"))).unwrap()
}

fn docker() -> Option<Docker> {
    match Docker::local().and_then(|docker| {
        docker.discover_gmsh(&CancellationToken::default())?;
        Ok(docker)
    }) {
        Ok(docker) => Some(docker),
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("region workflow: {error}"));
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn is_close(value: f64, expected: f64, relative: f64) -> bool {
    (value - expected).abs() <= relative * expected.abs()
}

#[test]
fn contacts_are_proposed_with_their_area_and_distance() {
    let Some(docker) = docker() else { return };
    let directory = tempfile::tempdir().unwrap();
    let report = docker
        .find_contacts(
            &fixture("blocks.step"),
            &shape("blocks"),
            ContactSearch::default(),
            directory.path(),
            SolveLimits::DEFAULT,
            &CancellationToken::default(),
        )
        .unwrap();
    let expected = [
        (
            "body-2",
            ContactKind::Touching,
            ContactModel::Bonded,
            1e-4,
            0.,
        ),
        (
            "body-3",
            ContactKind::Gap,
            ContactModel::Contact,
            1e-4,
            2e-4,
        ),
        (
            "body-4",
            ContactKind::Overlap,
            ContactModel::Contact,
            2.03e-4,
            -2e-8 / 2.03e-4,
        ),
    ];
    assert_eq!(report.contacts.len(), expected.len());
    for (contact, (second, kind, proposed, area, distance)) in report.contacts.iter().zip(expected)
    {
        assert_eq!(contact.first_body.0, "body-1");
        assert_eq!(contact.second_body.0, second);
        assert_eq!((contact.kind, contact.proposed), (kind, proposed));
        assert!(is_close(contact.area_m2, area, 1e-3), "{contact:?}");
        assert!(is_close(contact.distance_m, distance, 1e-3), "{contact:?}");
        assert_eq!(contact.area_is_exact, kind == ContactKind::Touching);
    }
}

fn openings(first: &str, second: &str) -> FluidRequest {
    serde_json::from_value(json!({
        "version": 1,
        "openings": [
            {"name": "inlet", "kind": "inlet", "at": {"rim_face": first}},
            {"name": "outlet", "kind": "outlet", "at": {"rim_face": second}}
        ]
    }))
    .unwrap()
}

#[test]
fn the_fluid_inside_a_housing_is_closed_named_and_meshed() {
    let Some(docker) = docker() else { return };
    let directory = tempfile::tempdir().unwrap();
    let token = CancellationToken::default();
    let destination = directory.path().join("fluid");
    let fluid = docker
        .extract_fluid(
            &fixture("housing.step"),
            &shape("housing"),
            &openings("face-3", "face-2"),
            &destination,
            directory.path(),
            SolveLimits::DEFAULT,
            &token,
        )
        .unwrap();
    assert!(is_close(fluid.volume_m3, PI * 1e-5, 1e-9));

    let request: MeshRequest = serde_json::from_value(json!({
        "version": 1,
        "geometry": fluid.geometry,
        "solver": "open_foam",
        "maximum_size_m": 0.005,
        "boundaries": fluid.boundaries,
        "volumes": [{"name": "fluid", "select": {"by": "remaining"}}]
    }))
    .unwrap();
    let job = MeshJob::new(request, &destination).unwrap();
    let mesh = docker
        .mesh(
            &job.stage().unwrap(),
            &job,
            directory.path(),
            SolveLimits::DEFAULT,
            &token,
        )
        .unwrap();
    let names: Vec<String> = mesh
        .mesh
        .regions()
        .into_iter()
        .map(|region| region.name)
        .collect();
    for name in ["inlet", "outlet", "wall", "fluid"] {
        assert!(names.iter().any(|found| found == name), "{names:?}");
    }
    assert!(mesh.mesh.unassigned_faces().is_empty());
}

#[test]
fn a_leak_is_reported_with_its_place() {
    let Some(docker) = docker() else { return };
    let directory = tempfile::tempdir().unwrap();
    let error = docker
        .extract_fluid(
            &fixture("leaking-housing.step"),
            &shape("leaking-housing"),
            &openings("face-3", "face-4"),
            &directory.path().join("fluid"),
            directory.path(),
            SolveLimits::DEFAULT,
            &CancellationToken::default(),
        )
        .unwrap_err();
    let SolveError::Fluid(FluidRefusal::Leak {
        place_m: Some([x, y, z]),
        ..
    }) = error
    else {
        panic!("{error}");
    };
    assert!((x - 0.011).abs() < 2e-3 && y.abs() < 1e-3 && (z - 0.06).abs() < 1e-3);
    assert!(!directory.path().join("fluid").exists());
}

fn project(directory: &Path, new_shape: &str, length_m: f64) -> Pipeline {
    let regions = [("root", "face-1"), ("tip", "face-2")]
        .map(|(name, face)| Region {
            name: name.into(),
            faces: vec![FaceId(face.into())],
        })
        .to_vec();
    let record = RegionDocument::record(shape("cantilever"), FaceOrigins::new(), regions).unwrap();
    let write = |name: &str, value: serde_json::Value| {
        fs::write(directory.join(name), value.to_string()).unwrap();
    };
    write("regions.json", json!(record));
    for (from, to) in [
        (format!("{new_shape}.geometry.json"), "geometry.json"),
        (format!("{new_shape}.step"), "shape.step"),
    ] {
        fs::copy(fixture(&from), directory.join(to)).unwrap();
    }
    write(
        "mesh.json",
        json!({
            "version": 1,
            "geometry": "shape.step",
            "solver": "calculix",
            "maximum_size_m": 0.02,
            "boundaries": [
                {"name": "root", "select": {"by": "region"}},
                {"name": "tip", "select": {"by": "region"}},
                {"name": "sides", "select": {"by": "remaining"}}
            ],
            "volumes": [{"name": "beam", "select": {"by": "remaining"}}]
        }),
    );
    let mut case: serde_json::Value =
        serde_json::from_str(include_str!("../templates/linear-cantilever.json")).unwrap();
    case["reference"]["length_m"] = json!(length_m);
    write("case.json", case);
    let document: PipelineDocument = serde_json::from_value(json!({
        "version": 1,
        "mesh": "mesh.json",
        "case": "case.json",
        "regions": {"record": "regions.json", "geometry": "geometry.json"}
    }))
    .unwrap();
    Pipeline::new(&document, directory).unwrap()
}

#[test]
fn loads_stay_on_their_faces_when_the_beam_grows() {
    if docker().is_none() {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let store = StageStore::open(&directory.path().join("stages")).unwrap();
    let run = project(directory.path(), "longer-cantilever", 1.1)
        .run(
            Docker::local,
            &store,
            |_, _| Ok(None),
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
    assert_eq!(
        run.result.verification_report.verdict,
        isogaze_verify::Verdict::Pass
    );
}

#[test]
fn a_lost_region_stops_the_run_before_a_tool_starts() {
    let directory = tempfile::tempdir().unwrap();
    let store = StageStore::open(&directory.path().join("stages")).unwrap();
    let error = project(directory.path(), "housing", 1.)
        .run(
            || panic!("a tool was started"),
            &store,
            |_, _| Ok(None),
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap_err();
    let message = error.to_string();
    assert!(matches!(error, SolveError::Regions(_)), "{message}");
    assert!(message.contains("root is lost") && message.contains("tip is lost"));
}
