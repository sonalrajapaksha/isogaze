use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    ContactKind, ContactModel, ContactSearch, Docker, FaceId, FaceOrigins, FluidRefusal,
    FluidRequest, GEOMETRY_GRANT, GeometryDocument, GeometryJob, GeometryLimits, GeometryResult,
    MeshJob, MeshRequest, Pipeline, PipelineDocument, Region, RegionDocument, SolveError,
    SolveLimits, Solver, StageStore, Surface, WallTime,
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
        leaks, is_complete, ..
    }) = error
    else {
        panic!("{error}");
    };
    let [leak] = leaks[..] else {
        panic!("{leaks:?}");
    };
    let [x, y, z] = leak.place_m;
    assert!(is_complete);
    assert!((x - 0.011).abs() < 2e-3 && y.abs() < 1e-3 && (z - 0.06).abs() < 1e-3);
    assert!(!directory.path().join("fluid").exists());
}

fn build(docker: &Docker, source: &str, directory: &Path) -> Option<GeometryResult> {
    let source = format!("from build123d import *\n{source}");
    let job = GeometryJob::build(&source, &Default::default(), GeometryLimits::default()).unwrap();
    match docker.geometry(
        &job,
        directory,
        GEOMETRY_GRANT.limits(WallTime::DEFAULT),
        &CancellationToken::default(),
    ) {
        Err(SolveError::Unsupported(reason)) => {
            isogaze_test_support::skip(format!("geometry service: {reason}"));
            None
        }
        built => Some(built.unwrap()),
    }
}

#[test]
fn bodies_that_meet_over_whole_faces_have_a_contact_and_a_fluid_volume() {
    let Some(docker) = docker() else { return };
    let directory = tempfile::tempdir().unwrap();
    let token = CancellationToken::default();
    let plates = "part = Compound([Box(20, 20, 5), Pos(0, 0, 5) * Box(20, 20, 5)])";
    let Some(plates) = build(&docker, plates, directory.path()) else {
        return;
    };
    let cad = directory.path().join("plates.step");
    fs::write(&cad, &plates.shape).unwrap();
    let report = docker
        .find_contacts(
            &cad,
            &plates.document,
            ContactSearch::default(),
            directory.path(),
            SolveLimits::DEFAULT,
            &token,
        )
        .unwrap();
    let [contact] = &report.contacts[..] else {
        panic!("{report:?}");
    };
    assert_eq!(contact.kind, ContactKind::Touching);
    assert!(is_close(contact.area_m2, 4e-4, 1e-9), "{contact:?}");

    let pipes =
        "tube = Cylinder(12, 50) - Cylinder(10, 50)\npart = Compound([tube, Pos(0, 0, 50) * tube])";
    let pipes = build(&docker, pipes, directory.path()).unwrap();
    let cad = directory.path().join("pipes.step");
    fs::write(&cad, &pipes.shape).unwrap();
    let ends = pipes.document.faces.iter();
    let mut ends: Vec<_> = ends
        .filter(|face| matches!(face.surface, Surface::Plane {}))
        .collect();
    ends.sort_by(|a, b| a.centre_m[2].total_cmp(&b.centre_m[2]));
    let volume = docker
        .extract_fluid(
            &cad,
            &pipes.document,
            &openings(&ends[0].id.0, &ends[ends.len() - 1].id.0),
            &directory.path().join("fluid"),
            directory.path(),
            SolveLimits::DEFAULT,
            &token,
        )
        .unwrap();
    assert!(
        is_close(volume.volume_m3, PI * 1e-4 * 0.1, 1e-6),
        "{volume:?}"
    );
}

const PIPE: &str = "
part = Cylinder(12, 100, align=(Align.CENTER, Align.CENTER, Align.MIN))
part -= Cylinder(10, 100, align=(Align.CENTER, Align.CENTER, Align.MIN))
for height, turn, radius in ((20, 0, 1.0), (55, 90, 1.5), (85, 200, 0.8)):
    part -= Rot(0, 0, turn) * Pos(11, 0, height) * Rot(0, 90, 0) * Cylinder(radius, 6)
";

#[test]
fn several_leaks_are_reported_at_once() {
    let Some(docker) = docker() else { return };
    let directory = tempfile::tempdir().unwrap();
    let Some(built) = build(&docker, PIPE, directory.path()) else {
        return;
    };
    let token = CancellationToken::default();
    let end = |side: f64| {
        let face =
            built.document.faces.iter().find(|face| {
                matches!(face.surface, Surface::Plane {}) && face.normal[2] * side > 0.9
            });
        face.unwrap().id.0.clone()
    };
    let cad = directory.path().join("pipe.step");
    fs::write(&cad, &built.shape).unwrap();
    let error = docker
        .extract_fluid(
            &cad,
            &built.document,
            &openings(&end(-1.), &end(1.)),
            &directory.path().join("fluid"),
            directory.path(),
            SolveLimits::DEFAULT,
            &token,
        )
        .unwrap_err();
    let SolveError::Fluid(FluidRefusal::Leak {
        leaks, is_complete, ..
    }) = &error
    else {
        panic!("{error}");
    };
    println!("{error}");
    assert!(is_complete);
    assert_eq!(leaks.len(), 3, "{error}");
    for (height, turn) in [(0.02, 0_f64), (0.055, 90.), (0.085, 200.)] {
        let (sine, cosine) = turn.to_radians().sin_cos();
        let near = leaks.iter().filter(|leak| {
            let [x, y, z] = leak.place_m;
            (x - 0.011 * cosine)
                .hypot(y - 0.011 * sine)
                .hypot(z - height)
                < 3e-3
        });
        assert_eq!(near.count(), 1, "{error}");
    }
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
    let Some(docker) = docker() else { return };
    match docker.discover(Solver::Calculix, &CancellationToken::default()) {
        Ok(_) => {}
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("region beam solve: {error}"));
            return;
        }
        Err(error) => panic!("{error}"),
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

#[test]
fn a_part_with_regions_reaches_the_mesher() {
    let directory = tempfile::tempdir().unwrap();
    let path = |name: &str| directory.path().join(name);
    project(directory.path(), "longer-cantilever", 1.1);
    let digest = "0".repeat(64);
    let part = json!({
        "version": 1,
        "part": {},
        "interfaces": {},
        "support_zone_mm": 0.0,
        "built": {
            "source_sha256": digest,
            "packages": digest,
            "regions": {},
            "origins": {},
            "step": fs::read_to_string(path("shape.step")).unwrap(),
        },
    });
    fs::write(path("shape.part"), part.to_string()).unwrap();
    let mut mesh: serde_json::Value =
        serde_json::from_slice(&fs::read(path("mesh.json")).unwrap()).unwrap();
    mesh["geometry"] = json!("shape.part");
    fs::write(path("mesh.json"), mesh.to_string()).unwrap();
    let document: PipelineDocument = serde_json::from_value(json!({
        "version": 1,
        "mesh": "mesh.json",
        "case": "case.json",
        "regions": {"record": "regions.json", "geometry": "geometry.json"}
    }))
    .unwrap();
    let error = Pipeline::new(&document, directory.path())
        .unwrap()
        .run(
            || Err(SolveError::Unavailable("the mesher was asked".into())),
            &StageStore::open(&path("stages")).unwrap(),
            |_, _| Ok(None),
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("the mesher was asked"), "{error}");
}
