use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    Docker, GEOMETRY_GRANT, SolveError, WallTime,
    draft::{BuiltPart, Feature, Part},
};
use serde_json::{Value, json};
use std::f64::consts::PI;

fn build(part: &Part) -> Option<Result<BuiltPart, String>> {
    let folder = tempfile::tempdir().unwrap();
    let built = Docker::local().and_then(|docker| {
        part.build(
            &docker,
            folder.path(),
            GEOMETRY_GRANT.limits(WallTime::DEFAULT),
            &CancellationToken::default(),
        )
    });
    match built {
        Err(SolveError::Unavailable(error)) => {
            isogaze_test_support::skip(format!("part shapes: {error}"));
            None
        }
        result => Some(result.map_err(|error| error.to_string())),
    }
}

fn volume_mm3(built: &BuiltPart) -> f64 {
    let bodies = &built.geometry.document.bodies;
    bodies.iter().filter_map(|body| body.volume_m3).sum::<f64>() * 1e9
}

fn is_close(value: f64, expected: f64) -> bool {
    (value - expected).abs() <= 1e-6 * expected
}

fn plate_with_hole(plane: Value, operation: Value) -> Value {
    json!({
        "plane": plane,
        "points_mm": [[2.0, 0.0], [12.0, 0.0], [12.0, 8.0], [2.0, 8.0], [7.0, 4.0]],
        "curves": [
            {"line": [0, 1]}, {"line": [1, 2]}, {"line": [2, 3]}, {"line": [3, 0]},
            {"circle": {"center": 4, "radius_mm": 2.0}}
        ],
        "constraints": [],
        "operation": operation,
    })
}

#[test]
fn a_sketch_extrudes_revolves_and_cuts() {
    let outline = 80. - PI * 4.;
    let block = "part = Box(40, 40, 10)";
    let cases = [
        ("", json!("xy"), json!({"extrude_mm": 5.0}), outline * 5.),
        (
            "",
            json!("xz"),
            json!({"revolve_degrees": 360.0}),
            outline * 2. * PI * 7.,
        ),
        (
            block,
            json!({"region": "top"}),
            json!({"cut_mm": 3.0}),
            16_000. - outline * 3.,
        ),
    ];
    for (source, plane, operation, expected) in cases {
        let mut part = Part {
            source: source.into(),
            sketch: Some(
                serde_json::from_value(plate_with_hole(plane, operation.clone())).unwrap(),
            ),
            ..Part::default()
        };
        if !source.is_empty() {
            part.regions.insert(
                "top".into(),
                "part.faces().filter_by(Axis.Z).sort_by(Axis.Z)[-1]".into(),
            );
        }
        let Some(built) = build(&part) else { return };
        let volume = volume_mm3(&built.unwrap());
        assert!(is_close(volume, expected), "{operation}: {volume} mm3");
    }
}

#[test]
fn a_sketch_needs_a_region_with_exactly_one_flat_face() {
    let source = "part = Box(40, 40, 10) + Pos(10, 0, 10) * Box(10, 10, 10) - Cylinder(2, 40)";
    for (region, found) in [
        ("part.faces().filter_by(Axis.Z)", "has 3 faces"),
        ("part.faces().filter_by(Axis.Z)[:0]", "has 0 faces"),
        (
            "part.faces().filter_by(GeomType.CYLINDER)[0]",
            "is not flat",
        ),
    ] {
        let part = Part {
            source: source.into(),
            sketch: Some(
                serde_json::from_value(plate_with_hole(
                    json!({"region": "pads"}),
                    json!({"cut_mm": 3.0}),
                ))
                .unwrap(),
            ),
            regions: [("pads".to_owned(), region.to_owned())].into(),
            ..Part::default()
        };
        let Some(built) = build(&part) else { return };
        let error = match built {
            Ok(_) => panic!("{region} was accepted"),
            Err(error) => error.to_string(),
        };
        println!("{error}");
        assert!(
            error.contains("region pads") && error.contains(found),
            "{error}"
        );
    }
}

fn assembly(mates: &str) -> Part {
    Part {
        source: "base = Box(40, 40, 6) - Pos(10, 0, 0) * Cylinder(3, 6)\npin = Rot(0, 90, 0) * Cylinder(3, 20)\nassembly = Assembly()\nassembly.add('base', base)\nassembly.add('pin', pin, 'red')".into(),
        features: vec![Feature {
            name: "mates".into(),
            source: format!("side = pin.faces().filter_by(GeomType.CYLINDER)[0]\nend = pin.faces().sort_by(Axis.X)[0]\nhole = base.faces().filter_by(GeomType.CYLINDER)[0]\nbottom = base.faces().sort_by(Axis.Z)[0]\n{mates}\npart = assembly.compound()"),
        }],
        ..Part::default()
    }
}

#[test]
fn mates_place_a_part_and_refuse_a_contradiction() {
    let coaxial = "assembly.coaxial('pin', side, 'base', hole)";
    let flush = "assembly.face_to_face('pin', end, 'base', bottom, gap=-20)";
    let Some(built) = build(&assembly(&format!("{coaxial}\n{flush}"))) else {
        return;
    };
    let document = built.unwrap().geometry.document;
    let pin = document
        .bodies
        .iter()
        .find(|body| document.part(&body.part).unwrap().name == "pin")
        .unwrap();
    assert!((pin.centre_m[0] - 0.010).abs() < 1e-8, "{pin:?}");
    assert!((pin.bounds.maximum_m[2] - 0.017).abs() < 1e-6, "{pin:?}");

    let overlapping = build(&assembly("assembly.fixed('pin', 'base')"))
        .unwrap()
        .unwrap_err();
    assert!(overlapping.contains("overlap"), "{overlapping}");
    let sideways = "assembly.face_to_face('pin', end, 'base', base.faces().sort_by(Axis.X)[0])";
    let contradiction = build(&assembly(&format!("{coaxial}\n{sideways}")))
        .unwrap()
        .unwrap_err();
    assert!(contradiction.contains("contradict"), "{contradiction}");
}

#[test]
fn blades_that_split_a_round_boss_keep_its_faces() {
    let source = "def rod(radius, start, end):
    return Pos((start + end) / 2, 0, 0) * Rot(0, 90, 0) * Cylinder(radius, end - start)
part = rod(16, 0, 18) + rod(40, 12, 18)
for angle in range(0, 360, 60):
    part += Rot(angle, 0, 0) * Pos(7, 0, 24) * Box(14, 6, 24)
part -= rod(8, -1, 19)
if all(face.radius for face in part.faces().filter_by(GeomType.CYLINDER)):
    raise ValueError('every round face has a radius, so this shape tests nothing')";
    let part = Part {
        source: source.into(),
        ..Part::default()
    };
    let Some(built) = build(&part) else {
        return;
    };
    assert_eq!(built.unwrap().geometry.document.bodies.len(), 1);
}

#[test]
fn a_parameter_cannot_hide_a_name_of_the_language() {
    let mut part = Part {
        source: "part = Box(10, 10, 10)".into(),
        ..Part::default()
    };
    part.parameters.insert(
        "round".into(),
        serde_json::from_value(json!({"unit": "mm", "min": 1.0, "max": 5.0, "value": 2.0}))
            .unwrap(),
    );
    let Some(built) = build(&part) else { return };
    let error = built.unwrap_err();
    assert!(error.contains("round cannot name a parameter"), "{error}");
}
