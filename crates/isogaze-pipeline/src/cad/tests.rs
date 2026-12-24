use super::{packages::GeometryPackages, *};
use crate::{Docker, EngineDigest, SolveError, WallTime};
use isogaze_core::{graph::CancellationToken, project::sha256_file};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase13/geometry")
        .join(name)
}

#[test]
fn the_shared_documents_describe_their_step_files() {
    for (name, parts, bodies, faces) in [("bracket", 1, 1, 12), ("assembly", 3, 2, 12)] {
        let folder = fixture(name);
        let document = GeometryDocument::read(&folder.join("geometry.json")).unwrap();
        let view = GeometryView::read(&folder.join("view.json")).unwrap();
        assert_eq!(
            document.source.shape_sha256,
            sha256_file(folder.join("shape.step")).unwrap()
        );
        assert_eq!(
            (
                document.parts.len(),
                document.bodies.len(),
                document.faces.len()
            ),
            (parts, bodies, faces)
        );
        assert_eq!(view.faces.len(), faces);
        assert!(
            view.faces
                .iter()
                .all(|face| document.face(&face.face).is_some())
        );
    }
}

#[test]
fn a_document_that_refers_to_a_missing_face_is_refused() {
    let mut document = GeometryDocument::read(&fixture("bracket").join("geometry.json")).unwrap();
    document.edges[0].faces[0] = FaceId("face-99".into());
    let error = GeometryDocument::parse(&serde_json::to_vec(&document).unwrap()).unwrap_err();
    assert!(error.to_string().contains("face-99"), "{error}");
}

fn service() -> Option<Docker> {
    match Docker::local().and_then(|docker| {
        docker.discover_gmsh(&CancellationToken::default())?;
        GeometryPackages::open()?;
        Ok(docker)
    }) {
        Ok(docker) => Some(docker),
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("geometry service: {error}"));
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn run(docker: &Docker, job: &GeometryJob) -> Result<GeometryResult, SolveError> {
    let staging = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    docker.geometry(
        job,
        staging.path(),
        GEOMETRY_GRANT.limits(WallTime::DEFAULT),
        &CancellationToken::default(),
    )
}

fn read(docker: &Docker, name: &str) -> Result<GeometryResult, SolveError> {
    run(
        docker,
        &GeometryJob::read(&fixture(name), GeometryLimits::default()).unwrap(),
    )
}

fn accept_all(document: &GeometryDocument) -> BTreeMap<ChangeId, ChangeState> {
    document
        .changes
        .iter()
        .map(|change| (change.id.clone(), ChangeState::Accepted))
        .collect()
}

fn near(value: f64, expected: f64) -> bool {
    (value - expected).abs() <= 1e-9 * expected.abs()
}

#[test]
fn an_assembly_keeps_names_colours_and_placements() {
    let Some(docker) = service() else { return };
    let result = read(&docker, "assembly/shape.step").unwrap();
    let parts = &result.document.parts;
    assert_eq!(
        parts
            .iter()
            .map(|part| part.name.as_str())
            .collect::<Vec<_>>(),
        ["Plate with bolt", "Plate", "Bolt"]
    );
    assert_eq!(parts[2].parent.as_ref(), Some(&parts[0].id));
    assert_eq!(parts[2].colour, Some(Colour("#d98c33".into())));
    assert!(near(parts[2].placement.translation_m[2], -0.02));
    let bolt = &result.document.bodies[1];
    let expected = std::f64::consts::PI * (0.005_f64.powi(2) * 0.03 + 0.009_f64.powi(2) * 0.006);
    assert!(near(bolt.volume_m3.unwrap(), expected));
    assert!((bolt.bounds.minimum_m[2] + 0.02).abs() < 1e-7);
}

#[test]
fn an_inch_part_keeps_its_unit_colour_and_tolerances() {
    let Some(docker) = service() else { return };
    let document = read(&docker, "inch_plate/shape.step").unwrap().document;
    assert_eq!(document.source.unit, LengthUnit::Inch);
    let volume = (8. - std::f64::consts::PI * 0.0625) * 0.5 * 0.0254_f64.powi(3);
    assert!(near(document.bodies[0].volume_m3.unwrap(), volume));
    let red = document
        .faces
        .iter()
        .find(|face| face.colour == Some(Colour("#cc3311".into())))
        .unwrap();
    let [flatness, diameter] = &document.tolerances[..] else {
        panic!("{:?}", document.tolerances)
    };
    assert_eq!(flatness.faces.as_slice(), std::slice::from_ref(&red.id));
    assert!(near(flatness.value_m.unwrap(), 0.002 * 0.0254));
    assert!(near(diameter.value_m.unwrap(), 0.0127));
    assert!(near(diameter.lower_m.unwrap(), -0.001 * 0.0254));
    assert!(near(diameter.upper_m.unwrap(), 0.002 * 0.0254));
}

#[test]
fn each_seeded_mistake_is_named() {
    let Some(docker) = service() else { return };
    use FindingKind::*;
    for (name, expected) in [
        ("open_shell", OpenShell),
        ("wrong_unit", UnlikelySize),
        ("self_intersection", SelfIntersection),
        ("size_lie", SizeMismatch),
        ("twice", DuplicateFace),
    ] {
        let document = read(&docker, &format!("faults/{name}.step"))
            .unwrap()
            .document;
        assert!(
            document
                .findings
                .iter()
                .any(|finding| finding.kind == expected),
            "{name}: {:?}",
            document.findings
        );
        assert!(document.changes.is_empty(), "{name}");
    }
    let error = read(&docker, "faults/cut_off.step").unwrap_err();
    assert!(error.to_string().contains("cut off"), "{error}");
}

#[test]
fn accepted_repairs_give_the_exact_shape() {
    let Some(docker) = service() else { return };
    let block = 0.04 * 0.03 * 0.02;
    for (name, expected, tolerance) in [
        ("gap", block, 1e-3),
        ("duplicate", block, 1e-9),
        ("sliver", block, 1e-9),
        ("small_edge", block, 1e-9),
        ("features", 0.1 * 0.06 * 0.02 - 0.012 * 0.04 * 0.0198, 1e-9),
    ] {
        let step = fixture(&format!("faults/{name}.step"));
        let limits = GeometryLimits::default();
        let reviewed = run(&docker, &GeometryJob::read(&step, limits).unwrap())
            .unwrap()
            .document;
        assert!(!reviewed.changes.is_empty(), "{name}");
        assert!(
            reviewed
                .changes
                .iter()
                .all(|change| change.state == ChangeState::Proposed && change.effect.is_none())
        );
        let job = GeometryJob::apply(&step, &reviewed, &accept_all(&reviewed), limits).unwrap();
        let repaired = run(&docker, &job).unwrap();
        let [body] = &repaired.document.bodies[..] else {
            panic!("{name}")
        };
        let volume = body.volume_m3.unwrap();
        assert!(
            (volume / expected - 1.).abs() <= tolerance,
            "{name}: {volume} and {expected}"
        );
        assert!(
            repaired
                .document
                .changes
                .iter()
                .all(|change| change.state == ChangeState::Accepted && change.effect.is_some())
        );
        let folder = tempfile::tempdir().unwrap();
        let written = folder.path().join("shape.step");
        fs::write(&written, &repaired.shape).unwrap();
        assert_eq!(
            sha256_file(&written).unwrap(),
            repaired.document.source.shape_sha256
        );
        let again = run(&docker, &GeometryJob::read(&written, limits).unwrap()).unwrap();
        assert!(near(again.document.bodies[0].volume_m3.unwrap(), volume));
    }
}

#[test]
fn only_reviewed_changes_within_the_declared_deviation_are_made() {
    let Some(docker) = service() else { return };
    let step = fixture("faults/features.step");
    let limits = GeometryLimits::default();
    let reviewed = run(&docker, &GeometryJob::read(&step, limits).unwrap())
        .unwrap()
        .document;
    let first = reviewed.changes[0].id.clone();
    let one = BTreeMap::from([
        (first.clone(), ChangeState::Accepted),
        (reviewed.changes[1].id.clone(), ChangeState::Refused),
    ]);
    let result = run(
        &docker,
        &GeometryJob::apply(&step, &reviewed, &one, limits).unwrap(),
    )
    .unwrap();
    let states = result
        .document
        .changes
        .iter()
        .map(|change| change.state)
        .collect::<Vec<_>>();
    assert_eq!(states[..2], [ChangeState::Accepted, ChangeState::Refused]);
    assert!(
        states[2..]
            .iter()
            .all(|state| *state == ChangeState::Proposed)
    );
    let kept = &reviewed.changes[1].faces[0];
    assert!(result.document.face(kept).is_some());

    let strict = GeometryLimits {
        maximum_volume_change: 1e-6,
        ..limits
    };
    let error = run(
        &docker,
        &GeometryJob::apply(&step, &reviewed, &one, strict).unwrap(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("more than the declared"),
        "{error}"
    );

    let mut other = reviewed.clone();
    other.changes[0].faces = reviewed.changes[1].faces.clone();
    let error = run(
        &docker,
        &GeometryJob::apply(&step, &other, &one, limits).unwrap(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("reviewed"), "{error}");
}

#[test]
fn missing_and_changed_packages_are_refused() {
    let folder = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let missing = GeometryPackages::open_in(Some(folder.path().to_owned())).unwrap_err();
    assert!(missing.to_string().contains("not installed"), "{missing}");

    let Some(docker) = service() else { return };
    let library = folder.path().join("lib");
    fs::create_dir(&library).unwrap();
    fs::write(library.join("pure.zip"), "changed").unwrap();
    for (files, message) in [
        (
            BTreeMap::from([("pure.zip".to_owned(), "0".repeat(64))]),
            "pure.zip was changed",
        ),
        (
            BTreeMap::from([
                ("pure.zip".to_owned(), "0".repeat(64)),
                ("lost.so".to_owned(), "0".repeat(64)),
            ]),
            "lost.so is missing",
        ),
        (BTreeMap::new(), "pure.zip was added"),
    ] {
        let error = docker
            .geometry_with(
                GeometryPackages {
                    digest: EngineDigest::new("a".repeat(64)).unwrap(),
                    library: library.clone(),
                    files,
                },
                &GeometryJob::read(&fixture("bracket/shape.step"), GeometryLimits::default())
                    .unwrap(),
                folder.path(),
                GEOMETRY_GRANT.limits(WallTime::DEFAULT),
                &CancellationToken::default(),
            )
            .unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
}
