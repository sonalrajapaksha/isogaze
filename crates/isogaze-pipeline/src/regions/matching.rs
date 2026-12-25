use super::FaceOrigins;
use crate::{
    cad::{Bounds, Face, FaceId, GeometryDocument, Surface},
    geometry::{Vector, dot, norm, scale, subtract},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const RELATIVE_LENGTH: f64 = 1e-6;
const SMALLEST_LENGTH_M: f64 = 1e-8;
const RELATIVE_SIZE: f64 = 1e-5;
const PARALLEL: f64 = 1. - 1e-9;
const LARGEST_REPEATED_GROUP: usize = 300;
const NEAREST_SHARE: f64 = 0.25;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum FaceMatch {
    Found(Vec<usize>),
    Merged { into: usize, with: Vec<usize> },
    Lost(String),
    Unclear { reason: String, options: Vec<usize> },
}

pub(super) struct Matcher<'a> {
    old: &'a [Face],
    new: &'a [Face],
    old_neighbours: Vec<Vec<usize>>,
    new_neighbours: Vec<Vec<usize>>,
    length: f64,
}

fn neighbours(faces: &[Face]) -> Vec<Vec<usize>> {
    let index: HashMap<&FaceId, usize> = faces
        .iter()
        .enumerate()
        .map(|(index, face)| (&face.id, index))
        .collect();
    faces
        .iter()
        .enumerate()
        .map(|(own, face)| {
            face.neighbours
                .iter()
                .filter_map(|id| index.get(id).copied())
                .filter(|&other| other != own)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        })
        .collect()
}

pub(super) fn same_size(a: f64, b: f64) -> bool {
    (a - b).abs() <= RELATIVE_SIZE * a.abs().max(b.abs())
}

fn parallel(a: Vector, b: Vector) -> bool {
    dot(a, b).abs() >= PARALLEL * norm(a) * norm(b)
}

fn from_axis(axis: Vector, origin: Vector, point: Vector) -> f64 {
    let offset = subtract(point, origin);
    let length = norm(axis);
    norm(subtract(
        offset,
        scale(axis, dot(offset, axis) / (length * length)),
    ))
}

fn alike(old: &Face, new: &Face) -> bool {
    match (&old.surface, &new.surface) {
        (Surface::Plane {}, Surface::Plane {}) => {
            dot(old.normal, new.normal) >= PARALLEL * norm(old.normal) * norm(new.normal)
        }
        (
            Surface::Cylinder {
                axis: a, hollow: c, ..
            },
            Surface::Cylinder {
                axis: b, hollow: d, ..
            },
        )
        | (
            Surface::Cone {
                axis: a, hollow: c, ..
            },
            Surface::Cone {
                axis: b, hollow: d, ..
            },
        )
        | (
            Surface::Torus {
                axis: a, hollow: c, ..
            },
            Surface::Torus {
                axis: b, hollow: d, ..
            },
        ) => c == d && parallel(*a, *b),
        (Surface::Sphere { hollow: a, .. }, Surface::Sphere { hollow: b, .. }) => a == b,
        (Surface::Freeform { kernel_type: a }, Surface::Freeform { kernel_type: b }) => {
            a == b && dot(old.normal, new.normal) >= 1. - RELATIVE_SIZE
        }
        _ => false,
    }
}

fn dimensions(surface: &Surface) -> [f64; 2] {
    match *surface {
        Surface::Plane {} | Surface::Freeform { .. } => [0.; 2],
        Surface::Cylinder { radius_m, .. } | Surface::Sphere { radius_m, .. } => [radius_m, 0.],
        Surface::Cone { half_angle_rad, .. } => [half_angle_rad, 0.],
        Surface::Torus {
            major_radius_m,
            minor_radius_m,
            ..
        } => [major_radius_m, minor_radius_m],
    }
}

fn same_dimensions(old: &Face, new: &Face) -> bool {
    dimensions(&old.surface)
        .into_iter()
        .zip(dimensions(&new.surface))
        .all(|(a, b)| same_size(a, b))
}

fn same_shape(old: &Face, new: &Face) -> bool {
    let extent = |bounds: &Bounds| subtract(bounds.maximum_m, bounds.minimum_m);
    let (a, b) = (extent(&old.bounds), extent(&new.bounds));
    alike(old, new)
        && same_dimensions(old, new)
        && same_size(old.area_m2, new.area_m2)
        && norm(subtract(a, b)) <= 1e-4 * norm(a).max(norm(b))
}

impl<'a> Matcher<'a> {
    pub(super) fn new(old: &'a GeometryDocument, new: &'a GeometryDocument) -> Self {
        let corners: Vec<Vector> = old
            .faces
            .iter()
            .flat_map(|face| [face.bounds.minimum_m, face.bounds.maximum_m])
            .collect();
        let size =
            crate::geometry::bounds(&corners).map_or(0., |(low, high)| norm(subtract(high, low)));
        Self {
            old: &old.faces,
            new: &new.faces,
            old_neighbours: neighbours(&old.faces),
            new_neighbours: neighbours(&new.faces),
            length: (RELATIVE_LENGTH * size).max(SMALLEST_LENGTH_M),
        }
    }

    fn near(&self, a: Vector, b: Vector) -> bool {
        norm(subtract(a, b)) <= self.length
    }

    fn identical(&self, old: usize, new: usize) -> bool {
        let (old, new) = (&self.old[old], &self.new[new]);
        same_shape(old, new) && self.near(old.centre_m, new.centre_m)
    }

    fn same_place(&self, old: usize, new: usize) -> bool {
        let (old, new) = (&self.old[old], &self.new[new]);
        alike(old, new)
            && match (&old.surface, &new.surface) {
                (Surface::Plane {}, _) => {
                    dot(old.normal, subtract(new.centre_m, old.centre_m)).abs() <= self.length
                }
                (
                    Surface::Cylinder {
                        axis, origin_m: a, ..
                    },
                    Surface::Cylinder { origin_m: b, .. },
                )
                | (
                    Surface::Cone {
                        axis, origin_m: a, ..
                    },
                    Surface::Cone { origin_m: b, .. },
                ) => from_axis(*axis, *a, *b) <= self.length,
                (Surface::Torus { origin_m: a, .. }, Surface::Torus { origin_m: b, .. })
                | (Surface::Sphere { origin_m: a, .. }, Surface::Sphere { origin_m: b, .. }) => {
                    self.near(*a, *b)
                }
                _ => false,
            }
            && self.overlap(
                &old.bounds,
                &new.bounds,
                matches!(old.surface, Surface::Plane {}),
            )
    }

    fn overlap(&self, a: &Bounds, b: &Bounds, is_flat: bool) -> bool {
        let needed = if is_flat { 2 } else { 3 };
        let shared: [f64; 3] = std::array::from_fn(|axis| {
            a.maximum_m[axis].min(b.maximum_m[axis]) - a.minimum_m[axis].max(b.minimum_m[axis])
        });
        shared.iter().all(|length| *length >= -self.length)
            && shared
                .iter()
                .filter(|length| **length > self.length)
                .count()
                >= needed
    }

    fn within(&self, inner: &Bounds, outer: &Bounds) -> bool {
        (0..3).all(|axis| {
            inner.minimum_m[axis] >= outer.minimum_m[axis] - self.length
                && inner.maximum_m[axis] <= outer.maximum_m[axis] + self.length
        })
    }

    fn support(&self, old: usize, new: usize, pairs: &BTreeMap<usize, usize>) -> (usize, usize) {
        let around: HashSet<usize> = self.new_neighbours[new].iter().copied().collect();
        let (mut agree, mut contradict) = (0, 0);
        for neighbour in &self.old_neighbours[old] {
            match pairs.get(neighbour) {
                Some(partner) if around.contains(partner) => agree += 1,
                Some(_) => contradict += 1,
                None => {}
            }
        }
        (agree, contradict)
    }

    fn supported(&self, old: usize, new: usize, pairs: &BTreeMap<usize, usize>) -> bool {
        let (agree, _) = self.support(old, new, pairs);
        let around = self.old_neighbours[old]
            .len()
            .max(self.new_neighbours[new].len());
        agree > 0 && 2 * agree >= around
    }

    pub(super) fn run(&self, allowed: impl Fn(usize, usize) -> bool) -> Vec<FaceMatch> {
        let mut results: Vec<Option<FaceMatch>> = vec![None; self.old.len()];
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        let mut pairs: BTreeMap<usize, usize> = BTreeMap::new();

        for (old, new) in one_to_one(self.old.len(), self.new.len(), |old, new| {
            allowed(old, new) && self.identical(old, new)
        }) {
            pairs.insert(old, new);
            taken.insert(new);
        }
        let shifted = self.shifted(&pairs);
        for old in shifted {
            results[old] = Some(FaceMatch::Unclear {
                reason: "a repeated shape moved onto the place of its neighbour, so the faces cannot be told apart".into(),
                options: pairs.remove(&old).into_iter().collect(),
            });
        }

        let mut proposed: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut merges: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (olds, news) in self.places(&pairs, &taken, &results, &allowed) {
            match (olds.as_slice(), news.as_slice()) {
                ([old], [new]) => {
                    proposed.insert(*old, vec![*new]);
                }
                ([old], pieces) if self.is_split(*old, pieces) => {
                    proposed.insert(*old, pieces.to_vec());
                }
                (parts, [new]) if self.is_merge(parts, *new) => {
                    merges.insert(*new, parts.to_vec());
                }
                (olds, news) => {
                    for old in olds {
                        results[*old] = Some(FaceMatch::Unclear {
                            reason:
                                "several faces lie on the same surface before and after the change"
                                    .into(),
                            options: news.to_vec(),
                        });
                    }
                }
            }
        }

        let claimed: BTreeSet<usize> = taken
            .iter()
            .copied()
            .chain(proposed.values().flatten().copied())
            .chain(merges.keys().copied())
            .collect();
        for group in self.shape_groups(&pairs, &results, &taken, &allowed) {
            let conflict = group.old.iter().any(|old| {
                proposed.contains_key(old) || merges.values().any(|parts| parts.contains(old))
            }) || group.new.iter().any(|new| claimed.contains(new));
            if conflict {
                for old in &group.old {
                    let place = proposed.remove(old).unwrap_or_default();
                    merges.retain(|_, parts| !parts.contains(old));
                    results[*old] = Some(FaceMatch::Unclear {
                        reason: "one face has the same place and another face has the same shape"
                            .into(),
                        options: place.into_iter().chain(group.new.iter().copied()).collect(),
                    });
                }
                proposed.retain(|_, news| !news.iter().any(|new| group.new.contains(new)));
                merges.retain(|new, _| !group.new.contains(new));
                continue;
            }
            match self.moved(&group) {
                Some(moves) => {
                    for (old, new) in moves {
                        proposed.insert(old, vec![new]);
                    }
                }
                None => {
                    for old in &group.old {
                        results[*old] = Some(FaceMatch::Unclear {
                            reason: "several faces have the same shape and moved".into(),
                            options: group.new.clone(),
                        });
                    }
                }
            }
        }

        let mut hopeful = pairs.clone();
        loop {
            hopeful.clone_from(&pairs);
            hopeful.extend(
                proposed
                    .iter()
                    .filter_map(|(old, news)| (news.len() == 1).then_some((*old, news[0]))),
            );
            let weak: Vec<usize> = proposed
                .iter()
                .filter(|(old, news)| !self.holds(**old, news, &hopeful))
                .map(|(old, _)| *old)
                .collect();
            if weak.is_empty() {
                break;
            }
            for old in weak {
                let options = proposed.remove(&old).unwrap_or_default();
                results[old] = Some(FaceMatch::Unclear {
                    reason: "a face that could fit has other neighbours".into(),
                    options,
                });
            }
        }
        pairs = hopeful;
        for (new, parts) in &merges {
            for old in parts {
                results[*old] = Some(FaceMatch::Merged {
                    into: *new,
                    with: parts.clone(),
                });
            }
        }
        let mut used: BTreeSet<usize> = pairs
            .values()
            .chain(proposed.values().flatten())
            .chain(merges.keys())
            .chain(&taken)
            .copied()
            .collect();
        for (old, news) in proposed {
            results[old] = Some(FaceMatch::Found(news));
        }

        let mut by_neighbours: BTreeMap<usize, usize> = BTreeMap::new();
        loop {
            let open: Vec<usize> = (0..self.old.len())
                .filter(|old| results[*old].is_none() && !pairs.contains_key(old))
                .collect();
            let found = one_to_one(self.old.len(), self.new.len(), |old, new| {
                open.contains(&old)
                    && !used.contains(&new)
                    && allowed(old, new)
                    && self.fits_by_neighbours(old, new, &pairs)
                    && !(0..self.new.len()).any(|other| {
                        other != new
                            && !used.contains(&other)
                            && alike(&self.old[old], &self.new[other])
                            && matches!(self.support(old, other, &pairs), (2.., 0))
                    })
            });
            if found.is_empty() {
                break;
            }
            for (old, new) in found {
                pairs.insert(old, new);
                used.insert(new);
                by_neighbours.insert(old, new);
            }
        }
        loop {
            let weak: Vec<(usize, usize)> = by_neighbours
                .iter()
                .map(|(old, new)| (*old, *new))
                .filter(|(old, new)| !self.fits_by_neighbours(*old, *new, &pairs))
                .collect();
            if weak.is_empty() {
                break;
            }
            for (old, new) in weak {
                by_neighbours.remove(&old);
                pairs.remove(&old);
                used.remove(&new);
            }
        }

        results
            .into_iter()
            .enumerate()
            .map(|(old, result)| {
                if let Some(new) = pairs.get(&old) {
                    return FaceMatch::Found(vec![*new]);
                }
                result.unwrap_or_else(|| self.unmatched(old, &used, &allowed))
            })
            .collect()
    }

    fn unmatched(
        &self,
        old: usize,
        used: &BTreeSet<usize>,
        allowed: &impl Fn(usize, usize) -> bool,
    ) -> FaceMatch {
        let options: Vec<usize> = (0..self.new.len())
            .filter(|new| {
                !used.contains(new) && allowed(old, *new) && alike(&self.old[old], &self.new[*new])
            })
            .collect();
        if options.is_empty() {
            FaceMatch::Lost("no face of the new shape fits it".into())
        } else {
            FaceMatch::Unclear {
                reason: "both its size and its place changed, and its neighbours do not settle it"
                    .into(),
                options,
            }
        }
    }

    fn fits_by_neighbours(&self, old: usize, new: usize, pairs: &BTreeMap<usize, usize>) -> bool {
        let (agree, contradict) = self.support(old, new, pairs);
        matches!(self.old[old].surface, Surface::Plane {})
            && alike(&self.old[old], &self.new[new])
            && contradict == 0
            && ((agree >= 3
                && 4 * agree
                    >= 3 * self.old_neighbours[old]
                        .len()
                        .max(self.new_neighbours[new].len()))
                || (agree >= 2 && self.outermost(old, new)))
    }

    fn outermost(&self, old: usize, new: usize) -> bool {
        let extreme = |faces: &[Face], own: &Face| {
            let level = dot(own.normal, own.centre_m);
            faces.iter().all(|face| {
                let furthest: f64 = (0..3)
                    .map(|axis| {
                        let slope = own.normal[axis];
                        slope
                            * if slope > 0. {
                                face.bounds.maximum_m[axis]
                            } else {
                                face.bounds.minimum_m[axis]
                            }
                    })
                    .sum();
                furthest <= level + self.length
            })
        };
        extreme(self.old, &self.old[old]) && extreme(self.new, &self.new[new])
    }

    fn holds(&self, old: usize, news: &[usize], pairs: &BTreeMap<usize, usize>) -> bool {
        match news {
            [new] if self.same_place(old, *new) => {
                let (a, b) = (&self.old[old], &self.new[*new]);
                let nested = self.within(&a.bounds, &b.bounds) || self.within(&b.bounds, &a.bounds);
                let ratio = a.area_m2.min(b.area_m2) / a.area_m2.max(b.area_m2);
                self.supported(old, *new, pairs)
                    || (nested && ratio >= 0.5 && self.support(old, *new, pairs).1 == 0)
            }
            [new] => {
                self.supported(old, *new, pairs)
                    && (matches!(self.old[old].surface, Surface::Plane {})
                        || self.is_only_move(old, *new, pairs))
            }
            pieces => pieces.iter().all(|piece| {
                let around: HashSet<usize> = self.new_neighbours[*piece].iter().copied().collect();
                self.old_neighbours[old]
                    .iter()
                    .any(|side| pairs.get(side).is_some_and(|new| around.contains(new)))
            }),
        }
    }

    fn is_only_move(&self, old: usize, new: usize, pairs: &BTreeMap<usize, usize>) -> bool {
        let reached: BTreeSet<usize> = pairs.values().copied().collect();
        let distance =
            |a: usize, b: usize| norm(subtract(self.old[a].centre_m, self.new[b].centre_m));
        let moved = distance(old, new);
        (0..self.new.len())
            .filter(|other| *other != new && alike(&self.old[old], &self.new[*other]))
            .all(|other| {
                reached.contains(&other)
                    && (distance(old, other) >= moved
                        || pairs
                            .iter()
                            .any(|(from, to)| *to == other && self.identical(*from, other)))
            })
            && (0..self.old.len())
                .filter(|other| *other != old && alike(&self.old[*other], &self.new[new]))
                .all(|other| {
                    pairs.get(&other).is_some_and(|partner| {
                        distance(other, new) >= moved || self.identical(other, *partner)
                    })
                })
    }

    fn is_split(&self, old: usize, pieces: &[usize]) -> bool {
        let whole = &self.old[old];
        pieces.iter().all(|piece| {
            self.within(&self.new[*piece].bounds, &whole.bounds)
                && same_dimensions(whole, &self.new[*piece])
        }) && pieces
            .iter()
            .map(|piece| self.new[*piece].area_m2)
            .sum::<f64>()
            <= whole.area_m2 * (1. + RELATIVE_SIZE)
    }

    fn is_merge(&self, parts: &[usize], new: usize) -> bool {
        let whole = &self.new[new];
        parts.iter().all(|part| {
            self.within(&self.old[*part].bounds, &whole.bounds)
                && same_dimensions(&self.old[*part], whole)
        }) && parts
            .iter()
            .map(|part| self.old[*part].area_m2)
            .sum::<f64>()
            <= whole.area_m2 * (1. + RELATIVE_SIZE)
    }

    fn places(
        &self,
        pairs: &BTreeMap<usize, usize>,
        taken: &BTreeSet<usize>,
        results: &[Option<FaceMatch>],
        allowed: &impl Fn(usize, usize) -> bool,
    ) -> Vec<(Vec<usize>, Vec<usize>)> {
        let mut open_old: BTreeSet<usize> = (0..self.old.len())
            .filter(|old| !pairs.contains_key(old) && results[*old].is_none())
            .collect();
        let open_new: Vec<usize> = (0..self.new.len())
            .filter(|new| !taken.contains(new))
            .collect();
        let mut groups = Vec::new();
        while let Some(first) = open_old.pop_first() {
            let mut olds = BTreeSet::from([first]);
            let mut news = BTreeSet::new();
            let mut waiting = vec![first];
            while let Some(old) = waiting.pop() {
                for &new in &open_new {
                    if news.contains(&new) || !allowed(old, new) || !self.same_place(old, new) {
                        continue;
                    }
                    news.insert(new);
                    let more: Vec<usize> = open_old
                        .iter()
                        .copied()
                        .filter(|other| allowed(*other, new) && self.same_place(*other, new))
                        .collect();
                    for other in more {
                        open_old.remove(&other);
                        olds.insert(other);
                        waiting.push(other);
                    }
                }
            }
            if !news.is_empty() {
                groups.push((olds.into_iter().collect(), news.into_iter().collect()));
            }
        }
        groups
    }

    fn shape_groups(
        &self,
        pairs: &BTreeMap<usize, usize>,
        results: &[Option<FaceMatch>],
        taken: &BTreeSet<usize>,
        allowed: &impl Fn(usize, usize) -> bool,
    ) -> Vec<ShapeGroup> {
        let mut open: BTreeSet<usize> = (0..self.old.len())
            .filter(|old| !pairs.contains_key(old) && results[*old].is_none())
            .collect();
        let mut groups = Vec::new();
        while let Some(first) = open.pop_first() {
            let new: Vec<usize> = (0..self.new.len())
                .filter(|new| {
                    !taken.contains(new)
                        && allowed(first, *new)
                        && same_shape(&self.old[first], &self.new[*new])
                })
                .collect();
            let old: Vec<usize> = std::iter::once(first)
                .chain(
                    open.iter()
                        .copied()
                        .filter(|other| same_shape(&self.old[first], &self.old[*other])),
                )
                .collect();
            open.retain(|other| !old.contains(other));
            let in_place = matches!((old.as_slice(), new.as_slice()), ([old], [new]) if self.same_place(*old, *new));
            if !new.is_empty() && !in_place {
                groups.push(ShapeGroup { old, new });
            }
        }
        groups
    }

    fn moved(&self, group: &ShapeGroup) -> Option<Vec<(usize, usize)>> {
        if group.old.len() != group.new.len() || group.old.len() > LARGEST_REPEATED_GROUP {
            return None;
        }
        let centre = |faces: &[Face], of: &[usize]| {
            crate::geometry::centroid(of.iter().map(|index| faces[*index].centre_m))
                .unwrap_or_default()
        };
        let shift = subtract(centre(self.new, &group.new), centre(self.old, &group.old));
        let place = |old: usize| self.old[old].centre_m;
        let together: Option<Vec<_>> = group
            .old
            .iter()
            .map(|&old| {
                let target = crate::geometry::add(place(old), shift);
                let new = group
                    .new
                    .iter()
                    .copied()
                    .find(|new| self.near(self.new[*new].centre_m, target))?;
                Some((old, new))
            })
            .collect();
        let reach = NEAREST_SHARE
            * self
                .closest_pair(self.old, &group.old)
                .min(self.closest_pair(self.new, &group.new));
        let nearest: Option<Vec<_>> = group
            .old
            .iter()
            .map(|&old| {
                let new = group
                    .new
                    .iter()
                    .copied()
                    .find(|new| norm(subtract(self.new[*new].centre_m, place(old))) < reach)?;
                Some((old, new))
            })
            .collect();
        match (together, nearest) {
            (Some(a), Some(b)) => (a == b).then_some(a),
            (a, b) => a.or(b),
        }
    }

    fn closest_pair(&self, faces: &[Face], of: &[usize]) -> f64 {
        let mut closest = f64::INFINITY;
        for (index, a) in of.iter().enumerate() {
            for b in &of[index + 1..] {
                closest = closest.min(norm(subtract(faces[*a].centre_m, faces[*b].centre_m)));
            }
        }
        closest
    }

    fn shifted(&self, pairs: &BTreeMap<usize, usize>) -> BTreeSet<usize> {
        let kept: BTreeSet<usize> = pairs.values().copied().collect();
        let mut suspicious = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for first in (0..self.old.len()).filter(|old| !pairs.contains_key(old)) {
            if !seen.insert(first) {
                continue;
            }
            let old: Vec<usize> = (0..self.old.len())
                .filter(|other| same_shape(&self.old[first], &self.old[*other]))
                .collect();
            seen.extend(old.iter().copied());
            let new: Vec<usize> = (0..self.new.len())
                .filter(|other| same_shape(&self.old[first], &self.new[*other]))
                .collect();
            let unmoved = old.iter().filter(|old| pairs.contains_key(old)).count();
            if unmoved == 0 || new.iter().all(|new| kept.contains(new)) {
                continue;
            }
            if old.len().max(new.len()) > LARGEST_REPEATED_GROUP
                || self.has_better_shift(&old, &new, unmoved)
            {
                suspicious.extend(old);
            }
        }
        suspicious
    }

    fn has_better_shift(&self, old: &[usize], new: &[usize], unmoved: usize) -> bool {
        let step = 4. * self.length;
        let key = |point: Vector| point.map(|value| (value / step).round() as i64);
        let places: HashSet<[i64; 3]> = new
            .iter()
            .map(|index| key(self.new[*index].centre_m))
            .collect();
        let hit = |point: Vector| {
            let [x, y, z] = key(point);
            (-1..=1).any(|a| {
                (-1..=1).any(|b| (-1..=1).any(|c| places.contains(&[x + a, y + b, z + c])))
            })
        };
        old.iter().any(|from| {
            new.iter().any(|to| {
                let shift = subtract(self.new[*to].centre_m, self.old[*from].centre_m);
                norm(shift) > step
                    && old
                        .iter()
                        .filter(|index| {
                            hit(crate::geometry::add(self.old[**index].centre_m, shift))
                        })
                        .count()
                        > unmoved
            })
        })
    }
}

struct ShapeGroup {
    old: Vec<usize>,
    new: Vec<usize>,
}

fn one_to_one(
    old_count: usize,
    new_count: usize,
    fits: impl Fn(usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    let mut by_new: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut by_old: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for old in 0..old_count {
        for new in (0..new_count).filter(|new| fits(old, *new)) {
            by_old.entry(old).or_default().push(new);
            by_new.entry(new).or_default().push(old);
        }
    }
    by_old
        .into_iter()
        .filter_map(|(old, news)| match news.as_slice() {
            [new] if by_new[new].len() == 1 => Some((old, *new)),
            _ => None,
        })
        .collect()
}

pub(super) fn same_origin<'a>(
    old: &'a GeometryDocument,
    new: &'a GeometryDocument,
    old_origins: &'a FaceOrigins,
    new_origins: &'a FaceOrigins,
) -> impl Fn(usize, usize) -> bool + 'a {
    move |a, b| {
        old_origins.is_empty()
            || new_origins.is_empty()
            || old_origins.get(&old.faces[a].id) == new_origins.get(&new.faces[b].id)
    }
}
