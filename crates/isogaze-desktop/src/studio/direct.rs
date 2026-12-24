use std::f64::consts::TAU;

use isogaze_pipeline::{Face, Surface};

const SQUARE: f64 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DirectEdit {
    MoveFace { mm: f64 },
    ResizeHole { diameter_mm: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hole {
    pub radius_mm: f64,
    length_mm: f64,
    axis: [f64; 3],
}

pub fn is_flat(face: &Face) -> bool {
    matches!(face.surface, Surface::Plane {})
}

pub fn hole(face: &Face) -> Result<Hole, String> {
    let Surface::Cylinder {
        axis,
        origin_m,
        radius_m,
        hollow: true,
    } = face.surface
    else {
        return Err("Pick the inner face of a round hole.".into());
    };
    let length_m = face.area_m2 / (TAU * radius_m);
    let offset: [f64; 3] = std::array::from_fn(|at| face.centre_m[at] - origin_m[at]);
    let along: f64 = (0..3).map(|at| offset[at] * axis[at]).sum();
    let off_axis = (0..3)
        .map(|at| (offset[at] - along * axis[at]).powi(2))
        .sum::<f64>()
        .sqrt();
    let is_square = (0..3).all(|at| {
        let extent = face.bounds.maximum_m[at] - face.bounds.minimum_m[at];
        let wanted =
            length_m * axis[at].abs() + 2. * radius_m * (1. - axis[at] * axis[at]).max(0.).sqrt();
        (extent - wanted).abs() <= SQUARE * (length_m + radius_m)
    });
    if off_axis > SQUARE * radius_m || !is_square {
        return Err(
            "This hole is not a full round hole with flat ends. Ask the agent to change it.".into(),
        );
    }
    Ok(Hole {
        radius_mm: 1e3 * radius_m,
        length_mm: 1e3 * length_m,
        axis,
    })
}

impl DirectEdit {
    pub fn source(self, face: &Face) -> Result<String, String> {
        let centre = vector(face.centre_m.map(|value| 1e3 * value));
        match self {
            Self::MoveFace { mm } => {
                if !is_flat(face) {
                    return Err("Only a flat face can be moved.".into());
                }
                if !mm.is_finite() || mm == 0. {
                    return Err("Enter a distance other than zero.".into());
                }
                let picked = pick("PLANE", face, &centre, "the face to move");
                let normal = vector(face.normal);
                Ok(if mm > 0. {
                    format!("{picked}part = part + extrude(picked, amount={mm}, dir={normal})\n")
                } else {
                    format!(
                        "{picked}part = part - extrude(picked, amount={}, dir={normal} * -1)\n",
                        -mm
                    )
                })
            }
            Self::ResizeHole { diameter_mm } => {
                let hole = hole(face)?;
                let radius = diameter_mm / 2.;
                if !radius.is_finite() || radius <= 0. || radius == hole.radius_mm {
                    return Err("Enter another diameter, larger than zero.".into());
                }
                let picked = pick("CYLINDER", face, &centre, "the hole to change");
                let place = format!("Plane(origin={centre}, z_dir={})", vector(hole.axis));
                let cylinder =
                    |radius: f64| format!("{place} * Cylinder({radius}, {})", hole.length_mm);
                let fill = if radius < hole.radius_mm {
                    format!("part = part + {}\n", cylinder(hole.radius_mm))
                } else {
                    String::new()
                };
                Ok(format!(
                    "{picked}{fill}part = part - {}\n",
                    cylinder(radius)
                ))
            }
        }
    }
}

fn same_plane(a: &Face, b: &Face) -> bool {
    let along = |vector: [f64; 3]| (0..3).map(|at| vector[at] * a.normal[at]).sum::<f64>();
    is_flat(a)
        && is_flat(b)
        && along(b.normal) > 1. - 1e-9
        && (along(b.centre_m) - along(a.centre_m)).abs() < 1e-6
}

pub fn region(faces: &[&Face], all: &[Face]) -> String {
    if let [face] = faces
        && all.iter().filter(|other| same_plane(face, other)).count() == 1
    {
        let normal = vector(face.normal);
        let centre = vector(face.centre_m.map(|value| 1e3 * value));
        return format!(
            "(lambda found: found if len(found) == 1 else [])([face for face in part.faces().filter_by(GeomType.PLANE) if face.normal_at().dot({normal}) > 0.999999 and abs((face.center(CenterOf.MASS) - {centre}).dot({normal})) < 0.001])"
        );
    }
    let selectors = faces.iter().map(|face| {
        let centre = vector(face.centre_m.map(|value| 1e3 * value));
        format!("(lambda matches: matches[0] if len(matches) == 1 else None)([face for face in part.faces() if {}])", measures(face, &centre))
    }).collect::<Vec<_>>();
    format!(
        "(lambda found: found if None not in found else [])([{}])",
        selectors.join(", ")
    )
}

fn measures(face: &Face, centre: &str) -> String {
    let area = face.area_m2 * 1e6;
    format!(
        "(face.center(CenterOf.MASS) - {centre}).length < 0.001 and abs(face.area - {area}) < 0.000001 * {area}"
    )
}

fn vector([x, y, z]: [f64; 3]) -> String {
    format!("Vector({x}, {y}, {z})")
}

fn pick(kind: &str, face: &Face, centre: &str, what: &str) -> String {
    let condition = measures(face, centre);
    format!(
        "matches = [face for face in part.faces().filter_by(GeomType.{kind}) if {condition}]\nif len(matches) != 1:\n    raise ValueError(\"{what} is not there any more or is ambiguous. Pick it again\")\npicked = matches[0]\n"
    )
}
