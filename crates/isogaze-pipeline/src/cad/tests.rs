use super::{
    packages::{EnginePackages, GEOMETRY},
    *,
};
use crate::{Docker, EngineDigest, SolveError, WallTime};
use isogaze_core::{
    graph::CancellationToken,
    project::{sha256_bytes, sha256_file},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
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
        EnginePackages::open(GEOMETRY)?;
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
    run_for(docker, job, WallTime::DEFAULT)
}

fn run_for(
    docker: &Docker,
    job: &GeometryJob,
    wall_time: WallTime,
) -> Result<GeometryResult, SolveError> {
    static ONE_CONTAINER: Mutex<()> = Mutex::new(());
    let _turn = ONE_CONTAINER.lock().unwrap_or_else(PoisonError::into_inner);
    let staging = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    docker.geometry(
        job,
        staging.path(),
        GEOMETRY_GRANT.limits(wall_time),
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
    assert_eq!(flatness.faces, std::slice::from_ref(&red.id));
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
        ("gap", block, 0.03 / 20.),
        ("duplicate", block, 1e-9),
        ("sliver", block, 1e-9),
        ("two_slivers", block, 1e-9),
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
        assert_eq!(
            sha256_bytes(&repaired.shape),
            repaired.document.source.shape_sha256
        );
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
fn a_change_that_makes_another_one_without_a_decision_is_refused() {
    let Some(docker) = service() else { return };
    let step = fixture("faults/two_slivers.step");
    let limits = GeometryLimits::default();
    let reviewed = run(&docker, &GeometryJob::read(&step, limits).unwrap())
        .unwrap()
        .document;
    let [first, second] = &reviewed.changes[..] else {
        panic!("{:?}", reviewed.changes)
    };
    let one = BTreeMap::from([(first.id.clone(), ChangeState::Accepted)]);
    let job = GeometryJob::apply(&step, &reviewed, &one, limits).unwrap();
    let error = run(&docker, &job).unwrap_err().to_string();
    assert!(error.contains("which nobody accepted"), "{error}");
    assert!(error.contains(&second.id.0), "{error}");
}

#[test]
fn engraved_and_raised_details_are_listed_measured_and_removed() {
    let Some(docker) = service() else { return };
    let step = fixture("faults/details.step");
    let limits = GeometryLimits {
        small_detail_m: Some(0.011),
        ..GeometryLimits::default()
    };
    let reviewed = run(&docker, &GeometryJob::read(&step, limits).unwrap())
        .unwrap()
        .document;
    let kinds = reviewed.changes.iter().map(|change| change.kind);
    assert_eq!(
        kinds.collect::<Vec<_>>(),
        [ChangeKind::RemoveDetail, ChangeKind::RemoveDetail]
    );
    assert!(
        reviewed
            .changes
            .iter()
            .all(|change| change.faces.len() == 7)
    );
    let job = GeometryJob::apply(&step, &reviewed, &accept_all(&reviewed), limits).unwrap();
    let repaired = run(&docker, &job).unwrap().document;
    let detail = (6. * 2. + 2. * 6.) * 0.5e-9;
    let mut moved = repaired
        .changes
        .iter()
        .map(|change| {
            let effect = change.effect.as_ref().unwrap();
            effect.volume_after_m3.unwrap() - effect.volume_before_m3.unwrap()
        })
        .collect::<Vec<_>>();
    moved.sort_by(f64::total_cmp);
    assert!((moved[0] + detail).abs() < 1e-15 && (moved[1] - detail).abs() < 1e-15);
    assert!(near(
        repaired.bodies[0].volume_m3.unwrap(),
        0.08 * 0.05 * 0.01
    ));
    assert_eq!(repaired.faces.len(), 6);
}

#[test]
fn an_impossible_change_is_skipped_and_the_others_are_made() {
    let Some(docker) = service() else { return };
    let step = fixture("faults/mixed.step");
    let limits = GeometryLimits::default();
    let reviewed = run(&docker, &GeometryJob::read(&step, limits).unwrap())
        .unwrap()
        .document;
    assert_eq!(reviewed.changes.len(), 4);
    let decisions = reviewed
        .changes
        .iter()
        .enumerate()
        .map(|(index, change)| {
            let state = if index == 1 {
                ChangeState::Refused
            } else {
                ChangeState::Accepted
            };
            (change.id.clone(), state)
        })
        .collect();
    let job = GeometryJob::apply(&step, &reviewed, &decisions, limits)
        .unwrap()
        .skipping_impossible_changes()
        .with_solids();
    let repaired = run(&docker, &job).unwrap();
    let states = repaired
        .document
        .changes
        .iter()
        .map(|change| change.state)
        .collect::<Vec<_>>();
    assert_eq!(
        states,
        [
            ChangeState::Skipped,
            ChangeState::Refused,
            ChangeState::Accepted,
            ChangeState::Accepted
        ]
    );
    let skipped = &repaired.document.changes[0];
    assert!(skipped.effect.is_none());
    assert!(
        skipped
            .skipped
            .as_ref()
            .unwrap()
            .contains("nobody accepted"),
        "{:?}",
        skipped.skipped
    );
    let faces = |body: &Body| {
        repaired
            .document
            .faces
            .iter()
            .filter(|face| face.body == body.id)
            .count()
    };
    assert_eq!(
        repaired
            .document
            .bodies
            .iter()
            .map(faces)
            .collect::<Vec<_>>(),
        [8, 6, 6]
    );
    for body in &repaired.document.bodies {
        assert!(near(body.volume_m3.unwrap(), 0.04 * 0.03 * 0.02));
    }
    let bodies = repaired
        .solids
        .iter()
        .flat_map(|solid| &solid.uses)
        .map(|used| used.body.clone())
        .collect::<Vec<_>>();
    assert_eq!(bodies.len(), 3);
}

#[test]
fn a_prepared_file_equals_its_reviewed_repairs_and_keeps_the_source_measures() {
    let Some(docker) = service() else { return };
    let step = fixture("faults/mixed.step");
    let limits = GeometryLimits::default();
    let kinds = [ChangeKind::RemoveSliverFace, ChangeKind::RemoveSmallEdge];
    let reviewed = run(&docker, &GeometryJob::read(&step, limits).unwrap())
        .unwrap()
        .document;
    let decisions = reviewed
        .changes
        .iter()
        .filter(|change| kinds.contains(&change.kind))
        .map(|change| (change.id.clone(), ChangeState::Accepted))
        .collect::<BTreeMap<_, _>>();
    assert!(!decisions.is_empty());
    let apply = GeometryJob::apply(&step, &reviewed, &decisions, limits)
        .unwrap()
        .skipping_impossible_changes()
        .with_solids();
    let applied = run(&docker, &apply).unwrap();
    let prepared = run(
        &docker,
        &GeometryJob::prepare(&step, &kinds, limits).unwrap(),
    )
    .unwrap();
    assert_eq!(prepared.document.bodies, applied.document.bodies);
    let shapes = |result: &GeometryResult| {
        result
            .solids
            .iter()
            .map(|solid| (solid.step.clone(), solid.uses.clone()))
            .collect::<Vec<_>>()
    };
    assert!(shapes(&prepared) == shapes(&applied));
    let source = prepared.prepared.unwrap();
    let volume: f64 = reviewed
        .bodies
        .iter()
        .filter_map(|body| body.volume_m3)
        .sum();
    let area: f64 = reviewed.bodies.iter().map(|body| body.area_m2).sum();
    assert!((source.volume_m3 / volume - 1.).abs() < 1e-12);
    assert!((source.area_m2 / area - 1.).abs() < 1e-12);
    assert_eq!(source.refused, None);
    assert_eq!(
        sha256_bytes(&prepared.shape),
        prepared.document.source.shape_sha256
    );
}

#[test]
fn equal_solids_share_one_file_and_keep_their_places() {
    let Some(docker) = service() else { return };
    let step = fixture("faults/mixed.step");
    let job = GeometryJob::read(&step, GeometryLimits::default())
        .unwrap()
        .with_solids();
    let result = run(&docker, &job).unwrap();
    let document = &result.document;
    let [single, pair] = &result.solids[..] else {
        panic!("{:?}", result.solids.len())
    };
    assert_eq!((single.uses.len(), pair.uses.len()), (1, 2));
    assert!(
        result
            .solids
            .iter()
            .all(|solid| solid.skin.starts_with(b"PK"))
    );
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("solid.step");
    fs::write(&path, &pair.step).unwrap();
    let own = run(
        &docker,
        &GeometryJob::read(&path, GeometryLimits::default()).unwrap(),
    )
    .unwrap()
    .document;
    for used in &pair.uses {
        assert_eq!(used.faces.len(), own.faces.len());
        for (name, face) in used.faces.iter().zip(&own.faces) {
            let placed = document.face(name).unwrap();
            assert!(near(placed.area_m2, face.area_m2));
            let place = &used.placement;
            for axis in 0..3 {
                let moved = place.translation_m[axis]
                    + (0..3)
                        .map(|column| place.rotation[axis][column] * face.centre_m[column])
                        .sum::<f64>();
                assert!((moved - placed.centre_m[axis]).abs() < 1e-9);
            }
        }
    }
    let [_, _, first, second] = &document.findings[..] else {
        panic!("{:?}", document.findings)
    };
    assert_eq!(first.kind, second.kind);
    assert!(second.message.contains(&second.faces[0].0), "{second:?}");
    let found = document.face(&second.faces[0]).unwrap();
    let at = second.at_m.unwrap();
    assert!((0..3).all(|axis| (found.centre_m[axis] - at[axis]).abs() < 1e-9));
}

#[test]
fn a_file_without_a_unit_needs_a_stated_one() {
    let Some(docker) = service() else { return };
    let step = fixture("faults/no_unit.step");
    let limits = GeometryLimits::default();
    let error = run(&docker, &GeometryJob::read(&step, limits).unwrap()).unwrap_err();
    assert!(error.to_string().contains("State the unit"), "{error}");
    let folder = tempfile::tempdir().unwrap();
    let round = folder.path().join("round.step");
    let text = fs::read_to_string(&step).unwrap().replacen(
        "ENDSEC;\nEND-ISO",
        "#9001=CYLINDRICAL_SURFACE('',#1,0.125);\nENDSEC;\nEND-ISO",
        1,
    );
    assert!(text.contains("#9001"));
    fs::write(&round, text).unwrap();
    let error = run(&docker, &GeometryJob::read(&round, limits).unwrap()).unwrap_err();
    assert!(error.to_string().contains("likely unit is inch"), "{error}");
    let read = run(
        &docker,
        &GeometryJob::read(&step, limits)
            .unwrap()
            .with_stated_unit(LengthUnit::Inch)
            .unwrap(),
    )
    .unwrap();
    let source = &read.document.source;
    assert_eq!((source.unit, source.unit_stated), (LengthUnit::Inch, true));
    assert_eq!(source.sha256, sha256_file(&step).unwrap());
    assert_eq!(source.shape_sha256, sha256_bytes(&read.shape));
    let inches = 40. * 30. * 20. * 0.0254_f64.powi(3);
    assert!(near(read.document.bodies[0].volume_m3.unwrap(), inches));

    let job =
        GeometryJob::apply(&step, &read.document, &accept_all(&read.document), limits).unwrap();
    let repaired = run(&docker, &job).unwrap().document;
    assert!(repaired.source.unit_stated);
    assert!(near(repaired.bodies[0].volume_m3.unwrap(), inches));

    let named = GeometryJob::read(&fixture("faults/sliver.step"), limits)
        .unwrap()
        .with_stated_unit(LengthUnit::Metre)
        .unwrap();
    let error = run(&docker, &named).unwrap_err();
    assert!(error.to_string().contains("names its own"), "{error}");
}

#[test]
fn missing_and_changed_packages_are_refused() {
    let folder = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let missing = EnginePackages::open_in(Some(folder.path().to_owned()), GEOMETRY).unwrap_err();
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
                EnginePackages {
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

const PLATE: &str = r#"from build123d import *
import math

with BuildPart() as plate:
    Box(parameters["length"], 40, 10)
    Hole(parameters["hole"] / 2)
plate.part.label = "Plate"
pin = Pos(0, 0, 20) * Cylinder(5, 10)
pin.label = "Pin"
part = Compound(label="Set", children=[plate.part, pin])
bore = plate.faces().filter_by(GeomType.CYLINDER)[0]
top = plate.faces().sort_by(Axis.Z)[-1]
regions = {"bore": bore, "from:plate/hole": [bore], "upper sides": [top, bore]}
"#;

#[test]
fn a_built_source_keeps_its_parts_regions_and_checksum() {
    let Some(docker) = service() else { return };
    let values = BTreeMap::from([("length".to_owned(), 80.), ("hole".to_owned(), 12.)]);
    let job = GeometryJob::build(PLATE, &values, GeometryLimits::default()).unwrap();
    let result = run(&docker, &job).unwrap();
    let document = &result.document;
    assert_eq!(document.source.format, SourceFormat::Build123d);
    let peak = result.container_peak_bytes.unwrap();
    assert!((1 << 26..=1 << 30).contains(&peak), "{peak}");
    assert_eq!(
        document
            .parts
            .iter()
            .map(|part| part.name.as_str())
            .collect::<Vec<_>>(),
        ["Set", "Plate", "Pin"]
    );
    let plate = (80. * 40. - std::f64::consts::PI * 36.) * 10. * 1e-9;
    assert!(near(document.bodies[0].volume_m3.unwrap(), plate));
    let [bore] = &result.regions["bore"][..] else {
        panic!("{:?}", result.regions)
    };
    assert!(matches!(
        document.face(bore).unwrap().surface,
        Surface::Cylinder { radius_m, hollow: true, .. } if near(radius_m, 0.006)
    ));
    assert_eq!(
        result.regions["from:plate/hole"],
        std::slice::from_ref(bore)
    );
    assert_eq!(result.regions["upper sides"].len(), 2);
    assert_eq!(sha256_bytes(&result.shape), document.source.shape_sha256);
    assert_eq!(run(&docker, &job).unwrap().shape, result.shape);
}

#[test]
fn a_hostile_or_wrong_source_is_refused_in_plain_words() {
    let Some(docker) = service() else { return };
    let short = WallTime::from_seconds(30).unwrap();
    for (source, message) in [
        (
            "import math\nimport socket\n",
            "line 2: the source imports socket",
        ),
        (
            "open('/etc/passwd')\n",
            "line 1: the source opens the file /etc/passwd",
        ),
        (
            "x = [c for c in ().__class__.__base__.__subclasses__() if c.__name__ == 'Popen'][0](['ls'])\n",
            "line 1: the source starts another program",
        ),
        ("part = 1 / 0\n", "line 1: ZeroDivisionError"),
        ("x = (\n", "line 1"),
        ("x = 1\n", "must set part"),
        ("while True:\n    pass\n", "ran longer than"),
        (
            "x = []\nwhile True:\n    x.append(bytearray(50_000_000))\n",
            "memory",
        ),
    ] {
        let job = GeometryJob::build(source, &BTreeMap::new(), GeometryLimits::default()).unwrap();
        let error = run_for(&docker, &job, short).unwrap_err();
        assert!(error.to_string().contains(message), "{source}: {error}");
    }
}

#[test]
fn an_even_skin_gives_a_mid_surface_with_a_size_limit_and_named_borders() {
    let Some(docker) = service() else { return };
    let path = fixture("inch_plate").join("shape.step");
    let document = run(
        &docker,
        &GeometryJob::read(&path, GeometryLimits::default()).unwrap(),
    )
    .unwrap()
    .document;
    let mut planes: Vec<_> = document.faces.iter().collect();
    planes.sort_by(|a, b| b.area_m2.total_cmp(&a.area_m2));
    let pair = [planes[0].id.clone(), planes[1].id.clone()];
    let size = planes[0].area_m2.sqrt() / 8.;
    let staging = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let skins = |step: &[u8]| {
        docker.even_skins(
            &document,
            step,
            &pair[..1],
            size,
            staging.path(),
            GEOMETRY_GRANT.limits(WallTime::DEFAULT),
            &CancellationToken::default(),
        )
    };
    let view = skins(&fs::read(&path).unwrap()).unwrap();
    let ReducedMesh::Sheet {
        points_m,
        triangles,
        borders,
        ..
    } = document
        .mid_surface(&view, std::slice::from_ref(&pair), 100_000)
        .unwrap()
    else {
        panic!("not a sheet")
    };
    let length = |a: usize, b: usize| {
        crate::geometry::norm(crate::geometry::subtract(points_m[a], points_m[b]))
    };
    let area: f64 = triangles
        .iter()
        .map(|&[a, b, c]| {
            crate::geometry::norm(crate::geometry::cross(
                crate::geometry::subtract(points_m[b], points_m[a]),
                crate::geometry::subtract(points_m[c], points_m[a]),
            )) / 2.
        })
        .sum();
    assert!((area - planes[0].area_m2).abs() < 1e-3 * planes[0].area_m2);
    assert!(
        triangles
            .iter()
            .all(|&[a, b, c]| length(a, b).max(length(b, c)).max(length(c, a)) < 1.6 * size)
    );
    let beside: Vec<_> = document
        .edges
        .iter()
        .filter(|edge| edge.faces.contains(&pair[0]))
        .collect();
    assert_eq!(borders.len(), beside.len());
    for edge in beside {
        let nodes = &borders[&edge.id.0];
        let along: f64 = nodes.windows(2).map(|pair| length(pair[0], pair[1])).sum();
        assert!((along - edge.length_m).abs() < 0.02 * edge.length_m);
    }
    assert!(skins(b"ISO-10303-21;").is_err());
}
