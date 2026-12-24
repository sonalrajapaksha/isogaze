use super::*;
use crate::cad::{
    Body, BodyId, BodyKind, Bounds, GEOMETRY_DOCUMENT_VERSION, GeometrySource, LengthUnit, Part,
    PartId, Placement, SourceFormat, Surface,
};
use std::f64::consts::PI;

#[derive(Clone, Copy)]
struct Hole {
    name: &'static str,
    at: [f64; 2],
    radius: f64,
}

struct Plate {
    size: [f64; 3],
    holes: Vec<Hole>,
    slot: Option<[f64; 2]>,
}

fn hole(name: &'static str, x: f64, y: f64, radius: f64) -> Hole {
    Hole {
        name,
        at: [x, y],
        radius,
    }
}

fn plane(
    id: &str,
    minimum_m: [f64; 3],
    maximum_m: [f64; 3],
    normal: [f64; 3],
    area_m2: f64,
) -> Face {
    Face {
        id: FaceId(id.into()),
        body: BodyId("b1".into()),
        surface: Surface::Plane {},
        area_m2,
        centre_m: std::array::from_fn(|axis| (minimum_m[axis] + maximum_m[axis]) / 2.),
        normal,
        bounds: Bounds {
            minimum_m,
            maximum_m,
        },
        colour: None,
        neighbours: Vec::new(),
    }
}

impl Plate {
    fn build(&self) -> GeometryDocument {
        let [x, y, z] = self.size;
        let cut: f64 = self.holes.iter().map(|hole| PI * hole.radius.powi(2)).sum();
        let mut faces = vec![
            plane("left", [0.; 3], [0., y, z], [-1., 0., 0.], y * z),
            plane("right", [x, 0., 0.], [x, y, z], [1., 0., 0.], y * z),
            plane("front", [0.; 3], [x, 0., z], [0., -1., 0.], x * z),
            plane("back", [0., y, 0.], [x, y, z], [0., 1., 0.], x * z),
            plane("bottom", [0.; 3], [x, y, 0.], [0., 0., -1.], x * y - cut),
        ];
        match self.slot {
            None => faces.push(plane(
                "top",
                [0., 0., z],
                [x, y, z],
                [0., 0., 1.],
                x * y - cut,
            )),
            Some([from, to]) => {
                let floor = z / 2.;
                faces.push(plane(
                    "top",
                    [0., 0., z],
                    [from, y, z],
                    [0., 0., 1.],
                    from * y,
                ));
                faces.push(plane(
                    "top2",
                    [to, 0., z],
                    [x, y, z],
                    [0., 0., 1.],
                    (x - to) * y,
                ));
                faces.push(plane(
                    "floor",
                    [from, 0., floor],
                    [to, y, floor],
                    [0., 0., 1.],
                    (to - from) * y,
                ));
                faces.push(plane(
                    "wall1",
                    [from, 0., floor],
                    [from, y, z],
                    [1., 0., 0.],
                    y * floor,
                ));
                faces.push(plane(
                    "wall2",
                    [to, 0., floor],
                    [to, y, z],
                    [-1., 0., 0.],
                    y * floor,
                ));
            }
        }
        let mut joins: Vec<(&str, &str)> = ["left", "right"]
            .into_iter()
            .flat_map(|a| ["front", "back", "bottom"].map(|b| (a, b)))
            .chain([("front", "bottom"), ("back", "bottom")])
            .collect();
        if self.slot.is_some() {
            joins.extend([
                ("left", "top"),
                ("right", "top2"),
                ("top", "wall1"),
                ("top2", "wall2"),
                ("floor", "wall1"),
                ("floor", "wall2"),
            ]);
            for side in ["front", "back"] {
                joins.extend(["top", "top2", "floor", "wall1", "wall2"].map(|face| (side, face)));
            }
        } else {
            joins.extend(["left", "right", "front", "back"].map(|side| (side, "top")));
        }
        for hole in &self.holes {
            let [cx, cy] = hole.at;
            faces.push(Face {
                surface: Surface::Cylinder {
                    axis: [0., 0., 1.],
                    origin_m: [cx, cy, 0.],
                    radius_m: hole.radius,
                    hollow: true,
                },
                ..plane(
                    hole.name,
                    [cx - hole.radius, cy - hole.radius, 0.],
                    [cx + hole.radius, cy + hole.radius, z],
                    [1., 0., 0.],
                    2. * PI * hole.radius * z,
                )
            });
            joins.extend([(hole.name, "top"), (hole.name, "bottom")]);
        }
        for (a, b) in joins {
            for (own, other) in [(a, b), (b, a)] {
                let face = faces.iter_mut().find(|face| face.id.0 == own).unwrap();
                face.neighbours.push(FaceId(other.into()));
            }
        }
        GeometryDocument {
            version: GEOMETRY_DOCUMENT_VERSION,
            source: GeometrySource {
                name: "plate.step".into(),
                sha256: "0".repeat(64),
                shape_sha256: "0".repeat(64),
                format: SourceFormat::Step,
                unit: LengthUnit::Millimetre,
                metres_per_unit: 1e-3,
                unit_stated: false,
                schema: None,
                kernel: "test".into(),
            },
            parts: vec![Part {
                id: PartId("p1".into()),
                parent: None,
                name: "plate".into(),
                colour: None,
                placement: Placement {
                    rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                    translation_m: [0.; 3],
                },
            }],
            bodies: vec![Body {
                id: BodyId("b1".into()),
                part: PartId("p1".into()),
                kind: BodyKind::Solid,
                volume_m3: Some(x * y * z),
                area_m2: faces.iter().map(|face| face.area_m2).sum(),
                centre_m: [x / 2., y / 2., z / 2.],
                bounds: Bounds {
                    minimum_m: [0.; 3],
                    maximum_m: self.size,
                },
                tolerance_m: 1e-7,
            }],
            faces,
            edges: Vec::new(),
            tolerances: Vec::new(),
            findings: Vec::new(),
            changes: Vec::new(),
            not_read: Vec::new(),
        }
    }
}

fn plate(size: [f64; 3], holes: Vec<Hole>) -> Plate {
    Plate {
        size,
        holes,
        slot: None,
    }
}

const SIZE: [f64; 3] = [0.1, 0.05, 0.01];

fn found(before: &Plate, after: &Plate, names: &[&str]) -> RegionOutcome {
    let regions = vec![Region {
        name: "chosen".into(),
        faces: names.iter().map(|name| FaceId((*name).into())).collect(),
    }];
    RegionDocument::record(before.build(), FaceOrigins::new(), regions)
        .unwrap()
        .match_with(&after.build(), &FaceOrigins::new())
        .regions
        .remove(0)
        .outcome
}

fn kept(names: &[&str]) -> RegionOutcome {
    RegionOutcome::Kept {
        faces: names.iter().map(|name| FaceId((*name).into())).collect(),
    }
}

#[test]
fn every_face_is_kept_when_the_plate_grows_in_all_directions() {
    let before = plate(SIZE, vec![hole("bore", 0.03, 0.02, 0.004)]);
    let after = plate([0.13, 0.06, 0.012], vec![hole("bore", 0.03, 0.02, 0.004)]);
    for face in ["left", "right", "front", "back", "top", "bottom", "bore"] {
        assert_eq!(found(&before, &after, &[face]), kept(&[face]), "{face}");
    }
}

#[test]
fn a_hole_is_kept_when_it_moves_or_changes_its_radius_but_not_both() {
    let before = plate(SIZE, vec![hole("bore", 0.03, 0.02, 0.004)]);
    for bore in [
        hole("bore", 0.06, 0.03, 0.004),
        hole("bore", 0.03, 0.02, 0.006),
    ] {
        assert_eq!(
            found(&before, &plate(SIZE, vec![bore]), &["bore"]),
            kept(&["bore"])
        );
    }
    let both = plate(SIZE, vec![hole("bore", 0.06, 0.03, 0.006)]);
    assert!(matches!(
        found(&before, &both, &["bore"]),
        RegionOutcome::Ambiguous { .. }
    ));
}

#[test]
fn holes_that_trade_places_or_shift_by_their_spacing_are_refused() {
    let traded = [
        plate(
            SIZE,
            vec![hole("a", 0.03, 0.02, 0.003), hole("b", 0.06, 0.02, 0.004)],
        ),
        plate(
            SIZE,
            vec![hole("a", 0.06, 0.02, 0.003), hole("b", 0.03, 0.02, 0.004)],
        ),
    ];
    let shifted = [0.02, 0.04].map(|start| {
        plate(
            SIZE,
            vec![
                hole("a", start, 0.02, 0.003),
                hole("b", start + 0.02, 0.02, 0.003),
                hole("c", start + 0.04, 0.02, 0.003),
            ],
        )
    });
    for [before, after] in [&traded, &shifted] {
        for name in ["a", "b"] {
            let outcome = found(before, after, &[name]);
            assert!(
                matches!(outcome, RegionOutcome::Ambiguous { .. }),
                "{name}: {outcome:?}"
            );
        }
    }
}

#[test]
fn a_removed_hole_is_lost_and_its_neighbour_is_kept() {
    let before = plate(
        SIZE,
        vec![hole("a", 0.03, 0.02, 0.003), hole("b", 0.06, 0.02, 0.004)],
    );
    let after = plate(SIZE, vec![hole("b", 0.06, 0.02, 0.004)]);
    assert!(matches!(
        found(&before, &after, &["a"]),
        RegionOutcome::Lost { .. }
    ));
    assert_eq!(found(&before, &after, &["b"]), kept(&["b"]));
}

#[test]
fn a_slot_splits_the_top_and_filling_it_joins_faces_of_one_region_only() {
    let whole = plate(SIZE, Vec::new());
    let cut = Plate {
        slot: Some([0.04, 0.05]),
        ..plate(SIZE, Vec::new())
    };
    assert_eq!(
        found(&whole, &cut, &["top"]),
        RegionOutcome::Split {
            faces: vec![FaceId("top".into()), FaceId("top2".into())]
        }
    );
    assert_eq!(found(&cut, &whole, &["top", "top2"]), kept(&["top"]));
    assert!(matches!(
        found(&cut, &whole, &["top"]),
        RegionOutcome::Ambiguous { .. }
    ));
}

#[test]
fn feature_history_settles_what_the_shape_cannot() {
    let origins = |names: &[&str]| -> FaceOrigins {
        names
            .iter()
            .map(|name| (FaceId((*name).into()), format!("{name}/side")))
            .collect()
    };
    let before = plate(SIZE, vec![hole("bore", 0.03, 0.02, 0.004)]);
    let after = plate(SIZE, vec![hole("bore", 0.06, 0.03, 0.006)]);
    let record = RegionDocument::record(
        before.build(),
        origins(&["bore", "top"]),
        vec![Region {
            name: "bearing".into(),
            faces: vec![FaceId("bore".into())],
        }],
    )
    .unwrap();
    let outcome = |origins: &FaceOrigins| {
        record
            .match_with(&after.build(), origins)
            .regions
            .remove(0)
            .outcome
    };
    assert_eq!(outcome(&origins(&["bore", "top"])), kept(&["bore"]));
    assert!(matches!(
        outcome(&origins(&["top"])),
        RegionOutcome::Lost { .. }
    ));
}

#[test]
fn history_does_not_hide_a_face_that_is_gone() {
    let bolts = |places: &[(&'static str, f64)], slot: Option<[f64; 2]>| {
        let holes = places.iter().map(|(name, x)| hole(name, *x, 0.02, 0.003));
        let mut plate = plate(SIZE, holes.collect());
        plate.slot = slot;
        plate.build()
    };
    let origins = |document: &GeometryDocument| -> FaceOrigins {
        let feature = |face: &Face| match face.surface {
            Surface::Cylinder { .. } => "holes/side",
            _ if face.id.0.starts_with("top") => "plate/top",
            _ => "plate/side",
        };
        let faces = document.faces.iter();
        faces
            .map(|face| (face.id.clone(), feature(face).into()))
            .collect()
    };
    let region = |name: &str, faces: &[&str]| Region {
        name: name.into(),
        faces: faces.iter().map(|face| FaceId((*face).into())).collect(),
    };
    let four = [("a", 0.01), ("b", 0.03), ("c", 0.05), ("d", 0.07)];
    let outcome = |before: GeometryDocument, after: GeometryDocument, region: Region| {
        let (old, new) = (origins(&before), origins(&after));
        let record = RegionDocument::record(before, old, vec![region]).unwrap();
        record.match_with(&after, &new).regions.remove(0).outcome
    };
    let holes = region("bolts", &["a", "b", "c", "d"]);
    let gone = outcome(bolts(&four, None), bolts(&four[..3], None), holes.clone());
    assert!(matches!(gone, RegionOutcome::Ambiguous { .. }), "{gone:?}");
    let mut replacement = bolts(&[("a", 0.01), ("new", 0.06)], None);
    let new = replacement
        .faces
        .iter_mut()
        .find(|face| face.id.0 == "new")
        .unwrap();
    if let Surface::Cylinder { radius_m, .. } = &mut new.surface {
        *radius_m = 0.006;
    }
    new.area_m2 *= 2.;
    let changed = outcome(
        bolts(&four[..2], None),
        replacement,
        region("bolts", &["a", "b"]),
    );
    assert!(
        matches!(changed, RegionOutcome::Ambiguous { .. }),
        "{changed:?}"
    );
    let shifted = four.map(|(name, x)| (name, x + 0.004));
    assert_eq!(
        outcome(bolts(&four, None), bolts(&shifted, None), holes),
        kept(&["a", "b", "c", "d"])
    );
    let top = region("top", &["top", "top2"]);
    assert_eq!(
        outcome(bolts(&[], Some([0.03, 0.05])), bolts(&[], None), top),
        kept(&["top"])
    );
}

#[test]
fn a_lost_region_stops_until_an_engineer_assigns_it() {
    let before = plate(SIZE, vec![hole("bore", 0.03, 0.02, 0.004)]);
    let after = plate(SIZE, vec![hole("other", 0.06, 0.03, 0.006)]).build();
    let record = RegionDocument::record(
        before.build(),
        FaceOrigins::new(),
        vec![Region {
            name: "bearing".into(),
            faces: vec![FaceId("bore".into())],
        }],
    )
    .unwrap();
    let error = record
        .match_with(&after, &FaceOrigins::new())
        .accepted()
        .unwrap_err();
    assert!(matches!(error, SolveError::Regions(_)));
    assert!(error.to_string().contains("bearing is ambiguous"));

    let assigned = BTreeMap::from([("bearing".to_owned(), vec![FaceId("other".into())])]);
    let assign = |engineer: &str| {
        record.reassign(
            after.clone(),
            FaceOrigins::new(),
            &assigned,
            engineer,
            "The bearing moved",
        )
    };
    assert!(assign(" ").is_err());
    let next = assign("A. Engineer").unwrap();
    assert_eq!(next.assignments.len(), 1);
    assert!(
        next.match_with(&after, &FaceOrigins::new())
            .accepted()
            .is_ok()
    );
}

fn turn_all(document: &GeometryDocument, angle: f64, shift: [f64; 3]) -> GeometryDocument {
    let tilt = 0.4_f64;
    let turn = |[x, y, z]: [f64; 3]| {
        let (x, y) = (
            x * angle.cos() - y * angle.sin(),
            x * angle.sin() + y * angle.cos(),
        );
        [
            x,
            y * tilt.cos() - z * tilt.sin(),
            y * tilt.sin() + z * tilt.cos(),
        ]
    };
    let place = |point| crate::geometry::add(turn(point), shift);
    let mut document = document.clone();
    for face in &mut document.faces {
        let corners: Vec<[f64; 3]> = (0..8)
            .map(|corner| {
                place(std::array::from_fn(|axis| {
                    if corner >> axis & 1 == 0 {
                        face.bounds.minimum_m[axis]
                    } else {
                        face.bounds.maximum_m[axis]
                    }
                }))
            })
            .collect();
        let (minimum_m, maximum_m) = crate::geometry::bounds(&corners).unwrap();
        face.bounds = Bounds {
            minimum_m,
            maximum_m,
        };
        face.centre_m = place(face.centre_m);
        face.normal = turn(face.normal);
        if let Surface::Cylinder { axis, origin_m, .. } = &mut face.surface {
            *axis = turn(*axis);
            *origin_m = place(*origin_m);
        }
    }
    document.faces.rotate_left(2);
    document
}

fn outcome_of(old: GeometryDocument, new: &GeometryDocument, name: &str) -> RegionOutcome {
    RegionDocument::record(
        old,
        FaceOrigins::new(),
        vec![Region {
            name: name.into(),
            faces: vec![FaceId(name.into())],
        }],
    )
    .unwrap()
    .match_with(new, &FaceOrigins::new())
    .regions
    .remove(0)
    .outcome
}

#[test]
fn a_part_turned_as_a_whole_is_found_again() {
    let part = plate(
        SIZE,
        vec![hole("a", 0.03, 0.02, 0.003), hole("b", 0.06, 0.02, 0.003)],
    )
    .build();
    for angle in [0.3, 1.9, 4.] {
        let turned = turn_all(&part, angle, [0.2, -0.1, 0.05]);
        for name in ["left", "right", "front", "back", "top", "bottom", "a", "b"] {
            assert_eq!(
                outcome_of(part.clone(), &turned, name),
                kept(&[name]),
                "{name} after {angle}"
            );
        }
    }
}

#[test]
fn a_turned_part_that_fits_itself_in_two_ways_keeps_only_what_both_agree_on() {
    let part = plate(SIZE, vec![hole("middle", 0.05, 0.025, 0.004)]).build();
    let turned = turn_all(&part, 0.7, [0.; 3]);
    assert_eq!(
        outcome_of(part.clone(), &turned, "middle"),
        kept(&["middle"])
    );
    assert!(matches!(
        outcome_of(part, &turned, "left"),
        RegionOutcome::Ambiguous { .. }
    ));
}

#[test]
fn a_change_that_looks_like_a_turn_is_refused() {
    let row = |start: f64| {
        plate(
            SIZE,
            vec![
                hole("a", start, 0.025, 0.003),
                hole("b", start + 0.02, 0.025, 0.003),
                hole("c", start + 0.04, 0.025, 0.003),
            ],
        )
        .build()
    };
    for name in ["a", "b", "c", "left", "right"] {
        assert!(
            matches!(
                outcome_of(row(0.02), &row(0.04), name),
                RegionOutcome::Ambiguous { .. }
            ),
            "{name}"
        );
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn step(&mut self, low: u64, high: u64) -> f64 {
        (low + self.next() % (high - low + 1)) as f64 * 1e-3
    }
}

fn is_clear(
    holes: &[Hole],
    candidate: Hole,
    except: Option<usize>,
    slot: Option<[f64; 2]>,
) -> bool {
    let [x, y] = candidate.at;
    let reach = candidate.radius + 1e-3;
    x > reach
        && x < 0.1 - reach
        && y > reach
        && y < 0.05 - reach
        && slot.is_none_or(|[from, to]| x + reach < from || x - reach > to)
        && holes.iter().enumerate().all(|(index, other)| {
            Some(index) == except || (x - other.at[0]).hypot(y - other.at[1]) > reach + other.radius
        })
}

#[test]
fn no_random_change_gives_a_wrong_match() {
    const NAMES: [&str; 4] = ["a", "b", "c", "d"];
    let mut random = Random(0x15a6_a2e5);
    let (mut right, mut refused, mut wrong) = (0, 0, Vec::new());
    for round in 0..10_000 {
        let mut before = plate(SIZE, Vec::new());
        for name in NAMES.into_iter().take(1 + (random.next() % 3) as usize) {
            let new = hole(
                name,
                random.step(5, 95),
                random.step(5, 45),
                random.step(2, 4),
            );
            if is_clear(&before.holes, new, None, None) {
                before.holes.push(new);
            }
        }
        let mut after = plate(SIZE, before.holes.clone());
        for index in 0..after.holes.len() {
            let mut next = after.holes[index];
            if random.chance(35) {
                next.at[0] += random.step(0, 40) - 0.02;
            }
            if random.chance(20) {
                next.at[1] += random.step(0, 20) - 0.01;
            }
            if random.chance(25) {
                next.radius = random.step(2, 5);
            }
            if is_clear(&after.holes, next, Some(index), None) {
                after.holes[index] = next;
            }
        }
        if random.chance(20) && !after.holes.is_empty() {
            after.holes.remove(0);
        }
        if random.chance(20) {
            let new = hole(
                "new",
                random.step(5, 95),
                random.step(5, 45),
                random.step(6, 7),
            );
            if is_clear(&after.holes, new, None, None) {
                after.holes.push(new);
            }
        }
        for axis in 0..3 {
            if random.chance(40) {
                after.size[axis] += random.step(1, 30);
            }
        }
        if after.holes.is_empty() && random.chance(50) {
            let from = random.step(20, 50);
            after.slot = Some([from, from + random.step(2, 20)]);
        }
        let (old, new) = (before.build(), after.build());
        let regions = old
            .faces
            .iter()
            .map(|face| Region {
                name: face.id.0.clone(),
                faces: vec![face.id.clone()],
            })
            .collect();
        let report = RegionDocument::record(old, FaceOrigins::new(), regions)
            .unwrap()
            .match_with(&new, &FaceOrigins::new());
        for region in report.regions {
            match &region.outcome {
                RegionOutcome::Kept { faces } | RegionOutcome::Split { faces } => {
                    let truth: Vec<&str> = new
                        .faces
                        .iter()
                        .map(|face| face.id.0.as_str())
                        .filter(|id| *id == region.name || (*id == "top2" && region.name == "top"))
                        .collect();
                    if faces.iter().map(|face| face.0.as_str()).eq(truth) {
                        right += 1;
                    } else {
                        wrong.push((
                            round,
                            region.name.clone(),
                            faces.clone(),
                            before.size,
                            after.size,
                            before
                                .holes
                                .iter()
                                .map(|h| (h.name, h.at, h.radius))
                                .collect::<Vec<_>>(),
                            after
                                .holes
                                .iter()
                                .map(|h| (h.name, h.at, h.radius))
                                .collect::<Vec<_>>(),
                            after.slot,
                        ));
                    }
                }
                RegionOutcome::Lost { .. } | RegionOutcome::Ambiguous { .. } => refused += 1,
            }
        }
    }
    println!("{right} right, {refused} refused, {} wrong", wrong.len());
    assert!(
        wrong.is_empty(),
        "{} wrong: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(12)]
    );
    assert!(right > 4 * refused, "{right} right, {refused} refused");
}
