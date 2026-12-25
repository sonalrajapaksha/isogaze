use super::matching::same_size;
use crate::{
    cad::{Face, GeometryDocument, Surface},
    geometry::{Vector, add, cross, dot, norm, scale, subtract, unit},
};
use std::collections::{BTreeSet, HashMap};

const RELATIVE_LENGTH: f64 = 1e-6;
const SMALLEST_LENGTH_M: f64 = 1e-8;
const PARALLEL: f64 = 1. - 1e-9;
const SMALLEST_SINE: f64 = 0.05;
const REFERENCES: usize = 40;
const MOST_TRIALS: usize = 20_000;

type Frame = [Vector; 3];

#[derive(Debug, PartialEq)]
pub(super) struct Motion {
    pub is_turned: bool,
    pub to: Vec<usize>,
}

struct Arrow {
    along: Vector,
    is_firm: bool,
}

struct References {
    faces: Vec<usize>,
    first: usize,
    second: Option<usize>,
}

struct Shape<'a> {
    faces: &'a [Face],
    around: Vec<BTreeSet<usize>>,
}

impl<'a> Shape<'a> {
    fn new(faces: &'a [Face]) -> Self {
        let index: HashMap<_, _> = faces
            .iter()
            .enumerate()
            .map(|(index, face)| (&face.id, index))
            .collect();
        Self {
            faces,
            around: faces
                .iter()
                .map(|face| {
                    face.neighbours
                        .iter()
                        .filter_map(|id| index.get(id).copied())
                        .collect()
                })
                .collect(),
        }
    }

    fn arrows(&self, faces: &[usize], firm_m: f64) -> Vec<Arrow> {
        let start = self.faces[faces[0]].centre_m;
        faces
            .iter()
            .flat_map(|&index| {
                let face = &self.faces[index];
                let away = subtract(face.centre_m, start);
                let centre = Arrow {
                    along: away,
                    is_firm: norm(away) > firm_m,
                };
                let normal = matches!(face.surface, Surface::Plane {}).then_some(Arrow {
                    along: face.normal,
                    is_firm: true,
                });
                std::iter::once(centre).chain(normal)
            })
            .collect()
    }
}

fn is_congruent(old: &Face, new: &Face) -> bool {
    same_size(old.area_m2, new.area_m2)
        && match (&old.surface, &new.surface) {
            (Surface::Plane {}, Surface::Plane {}) => true,
            (
                Surface::Cylinder {
                    radius_m: a,
                    hollow: c,
                    ..
                },
                Surface::Cylinder {
                    radius_m: b,
                    hollow: d,
                    ..
                },
            )
            | (
                Surface::Sphere {
                    radius_m: a,
                    hollow: c,
                    ..
                },
                Surface::Sphere {
                    radius_m: b,
                    hollow: d,
                    ..
                },
            )
            | (
                Surface::Cone {
                    half_angle_rad: a,
                    hollow: c,
                    ..
                },
                Surface::Cone {
                    half_angle_rad: b,
                    hollow: d,
                    ..
                },
            ) => same_size(*a, *b) && c == d,
            (
                Surface::Torus {
                    major_radius_m: a,
                    minor_radius_m: b,
                    hollow: e,
                    ..
                },
                Surface::Torus {
                    major_radius_m: c,
                    minor_radius_m: d,
                    hollow: f,
                    ..
                },
            ) => same_size(*a, *c) && same_size(*b, *d) && e == f,
            (Surface::Freeform { kernel_type: a }, Surface::Freeform { kernel_type: b }) => a == b,
            _ => false,
        }
}

fn axis(surface: &Surface) -> Option<Vector> {
    match surface {
        Surface::Cylinder { axis, .. }
        | Surface::Cone { axis, .. }
        | Surface::Torus { axis, .. } => Some(*axis),
        Surface::Plane {} | Surface::Sphere { .. } | Surface::Freeform { .. } => None,
    }
}

fn is_oblique(a: Vector, b: Vector) -> bool {
    norm(cross(a, b)) > SMALLEST_SINE * norm(a) * norm(b)
}

fn frame(first: Vector, second: Option<Vector>) -> Option<Frame> {
    let first = unit(first)?;
    let second = second.unwrap_or_else(|| {
        if first[0].abs() < 0.5 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        }
    });
    let third = unit(cross(first, second))?;
    Some([first, cross(third, first), third])
}

fn turn(from: &Frame, to: &Frame, vector: Vector) -> Vector {
    (0..3).fold([0.; 3], |sum, axis| {
        add(sum, scale(to[axis], dot(from[axis], vector)))
    })
}

pub(super) fn whole_motions(
    old: &GeometryDocument,
    new: &GeometryDocument,
    allowed: impl Fn(usize, usize) -> bool,
) -> Vec<Motion> {
    if old.faces.len() != new.faces.len() || old.faces.is_empty() {
        return Vec::new();
    }
    let (old, new) = (Shape::new(&old.faces), Shape::new(&new.faces));
    let partners: Vec<Vec<usize>> = (0..old.faces.len())
        .map(|a| {
            (0..new.faces.len())
                .filter(|&b| {
                    allowed(a, b)
                        && old.around[a].len() == new.around[b].len()
                        && is_congruent(&old.faces[a], &new.faces[b])
                })
                .collect()
        })
        .collect();
    if partners.iter().any(Vec::is_empty) {
        return Vec::new();
    }
    let size = old
        .faces
        .iter()
        .map(|face| norm(subtract(face.centre_m, old.faces[0].centre_m)))
        .fold(0., f64::max);
    let length = (RELATIVE_LENGTH * size).max(SMALLEST_LENGTH_M);
    let firm = SMALLEST_SINE * size;
    let references = references(&old, &partners, firm);
    let trials = references
        .faces
        .iter()
        .map(|&face| partners[face].len())
        .fold(1, usize::saturating_mul);
    if trials > MOST_TRIALS {
        return Vec::new();
    }
    let from_arrows = old.arrows(&references.faces, firm);
    let frame_of = |arrows: &[Arrow]| {
        frame(
            arrows[references.first].along,
            references.second.map(|index| arrows[index].along),
        )
    };
    let Some(from) = frame_of(&from_arrows) else {
        return Vec::new();
    };
    let mut found: Vec<Motion> = Vec::new();
    for trial in 0..trials {
        let mut rest = trial;
        let images: Vec<usize> = references
            .faces
            .iter()
            .map(|&face| {
                let options = &partners[face];
                let image = options[rest % options.len()];
                rest /= options.len();
                image
            })
            .collect();
        let to_arrows = new.arrows(&images, firm);
        let same_lengths = from_arrows
            .iter()
            .zip(&to_arrows)
            .all(|(a, b)| (norm(a.along) - norm(b.along)).abs() <= length);
        let Some(to) = frame_of(&to_arrows).filter(|_| same_lengths) else {
            continue;
        };
        let carry = |vector: Vector| turn(&from, &to, vector);
        let start = old.faces[references.faces[0]].centre_m;
        let end = new.faces[images[0]].centre_m;
        let Some(image) = image_of(
            &old,
            &new,
            &partners,
            &carry,
            |point| add(end, carry(subtract(point, start))),
            length,
        ) else {
            continue;
        };
        let is_turned = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]
            .into_iter()
            .any(|axis| norm(subtract(carry(axis), axis)) > RELATIVE_LENGTH);
        match found.iter_mut().find(|motion| motion.to == image) {
            Some(same) => same.is_turned &= is_turned,
            None => found.push(Motion {
                is_turned,
                to: image,
            }),
        }
    }
    found
}

fn references(old: &Shape, partners: &[Vec<usize>], firm_m: f64) -> References {
    let mut order: Vec<usize> = (0..old.faces.len()).collect();
    order.sort_by_key(|&face| partners[face].len());
    let first = order[0];
    let others = &order[1..order.len().min(REFERENCES)];
    let pairs = others.iter().map(|&a| vec![first, a]);
    let triples = others
        .iter()
        .enumerate()
        .flat_map(|(place, &a)| others[place + 1..].iter().map(move |&b| vec![first, a, b]));
    let oblique = pairs.clone().chain(triples).find_map(|faces| {
        let arrows = old.arrows(&faces, firm_m);
        let firm: Vec<usize> = (0..arrows.len())
            .filter(|&index| arrows[index].is_firm)
            .collect();
        firm.iter().enumerate().find_map(|(place, &a)| {
            firm[place + 1..]
                .iter()
                .find(|&&b| is_oblique(arrows[a].along, arrows[b].along))
                .map(|&b| References {
                    faces: faces.clone(),
                    first: a,
                    second: Some(b),
                })
        })
    });
    oblique
        .or_else(|| {
            pairs.chain([vec![first]]).find_map(|faces| {
                let place = old
                    .arrows(&faces, firm_m)
                    .iter()
                    .position(|arrow| arrow.is_firm)?;
                Some(References {
                    faces,
                    first: place,
                    second: None,
                })
            })
        })
        .unwrap_or(References {
            faces: vec![first],
            first: 0,
            second: None,
        })
}

fn image_of(
    old: &Shape,
    new: &Shape,
    partners: &[Vec<usize>],
    carry: &impl Fn(Vector) -> Vector,
    place: impl Fn(Vector) -> Vector,
    length: f64,
) -> Option<Vec<usize>> {
    let mut used = BTreeSet::new();
    let to: Vec<usize> = old
        .faces
        .iter()
        .enumerate()
        .map(|(index, face)| {
            let centre = place(face.centre_m);
            let mut fitting = partners[index].iter().copied().filter(|&other| {
                let other = &new.faces[other];
                let same_direction = match (axis(&face.surface), axis(&other.surface)) {
                    (Some(a), Some(b)) => dot(carry(a), b).abs() >= PARALLEL * norm(a) * norm(b),
                    _ if matches!(face.surface, Surface::Plane {}) => {
                        dot(carry(face.normal), other.normal)
                            >= PARALLEL * norm(face.normal) * norm(other.normal)
                    }
                    _ => true,
                };
                same_direction && norm(subtract(centre, other.centre_m)) <= 2. * length
            });
            let only = fitting.next()?;
            (fitting.next().is_none() && used.insert(only)).then_some(only)
        })
        .collect::<Option<_>>()?;
    let keeps_neighbours = old.around.iter().enumerate().all(|(index, around)| {
        around
            .iter()
            .map(|&other| to[other])
            .collect::<BTreeSet<_>>()
            == new.around[to[index]]
    });
    keeps_neighbours.then_some(to)
}
