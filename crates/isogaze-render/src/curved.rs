use crate::{
    VectorDisplay, evaluate_components,
    outer_faces::{corners_of, faces_of, outer_faces},
};
use isogaze_core::{
    CellBlock, Dataset, Field,
    shape::{self, Element, MAX_LEVEL, Split},
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::OnceLock,
};

const FINEST: u32 = 3;
const MOST_FINE_TRIANGLES: usize = 2_000_000;
const MOST_CURVED_TRIANGLES: usize = 4_000_000;
const FACE_TYPES: [u8; 5] = [5, 9, 22, 23, 28];
const NO_NODE: (u64, u64) = (u64::MAX, 0);

pub(crate) type Weights = Vec<(usize, f64)>;
pub(crate) type EdgeKey = [(u64, u64); 3];

pub(crate) struct Triangle {
    pub(crate) places: [usize; 3],
    pub(crate) middle: Weights,
}

pub(crate) struct Side {
    pub(crate) places: [usize; 2],
    pub(crate) middle: [f64; 3],
}

pub(crate) struct Pattern {
    pub(crate) element: &'static Element,
    pub(crate) split: &'static Split,
    pub(crate) triangles: Vec<Triangle>,
    pub(crate) sides: Vec<Side>,
    pub(crate) is_on_a_side: Vec<bool>,
}

pub(crate) fn weights_at(element: &Element, at: [f64; 3]) -> Weights {
    element.functions(at).weights[..element.nodes]
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, weight)| *weight != 0.0)
        .collect()
}

fn middle_of(split: &Split, places: &[usize]) -> [f64; 3] {
    std::array::from_fn(|axis| {
        places
            .iter()
            .map(|&place| split.places[place].at[axis])
            .sum::<f64>()
            / places.len() as f64
    })
}

impl Pattern {
    fn new(element: &'static Element, level: u32) -> Self {
        let split = element.split(level);
        let mut triangles = Vec::new();
        let mut uses: BTreeMap<[usize; 2], (usize, [usize; 2])> = BTreeMap::new();
        for piece in &split.pieces {
            let places = &piece.places;
            for last in 2..places.len() {
                let places = [places[0], places[last - 1], places[last]];
                triangles.push(Triangle {
                    places,
                    middle: weights_at(element, middle_of(split, &places)),
                });
            }
            for (index, &a) in places.iter().enumerate() {
                let b = places[(index + 1) % places.len()];
                uses.entry([a.min(b), a.max(b)]).or_insert((0, [a, b])).0 += 1;
            }
        }
        let sides: Vec<_> = uses
            .into_values()
            .filter(|(count, _)| *count == 1)
            .map(|(_, places)| Side {
                places,
                middle: middle_of(split, &places),
            })
            .collect();
        let mut is_on_a_side = vec![false; split.places.len()];
        for place in sides.iter().flat_map(|side| side.places) {
            is_on_a_side[place] = true;
        }
        Self {
            element,
            split,
            triangles,
            sides,
            is_on_a_side,
        }
    }

    pub(crate) fn of_face(face_type: u8, level: u32) -> Option<&'static Self> {
        static PATTERNS: OnceLock<Vec<OnceLock<Pattern>>> = OnceLock::new();
        let levels = MAX_LEVEL as usize + 1;
        let row = FACE_TYPES.iter().position(|&known| known == face_type)?;
        let element = shape::element(face_type)?;
        let patterns = PATTERNS.get_or_init(|| {
            (0..FACE_TYPES.len() * levels)
                .map(|_| OnceLock::new())
                .collect()
        });
        let level = level.min(MAX_LEVEL);
        Some(patterns[row * levels + level as usize].get_or_init(|| Self::new(element, level)))
    }
}

pub(crate) fn level_for(faces: usize) -> u32 {
    let fits = |level: u32, most: usize| (faces * 2) << (2 * level) <= most;
    match (2..=FINEST)
        .rev()
        .find(|&level| fits(level, MOST_FINE_TRIANGLES))
    {
        Some(level) => level,
        None => u32::from(fits(1, MOST_CURVED_TRIANGLES)),
    }
}

pub(crate) fn most_triangles(faces: usize) -> usize {
    (faces * 2) << (2 * level_for(faces))
}

pub(crate) fn edge_key(nodes: &[u64], weights: &Weights) -> EdgeKey {
    let mut key = [NO_NODE; 3];
    for (slot, &(node, weight)) in key.iter_mut().zip(weights) {
        *slot = (nodes[node], weight.to_bits());
    }
    key.sort_unstable();
    key
}

pub(crate) fn place(dataset: &Dataset, nodes: &[u64], weights: &Weights) -> [f64; 3] {
    let base = dataset.points[nodes[0] as usize];
    let mut moved = [0.0; 3];
    for &(node, weight) in weights {
        let point = dataset.points[nodes[node] as usize];
        for axis in 0..3 {
            moved[axis] += weight * (point[axis] - base[axis]);
        }
    }
    std::array::from_fn(|axis| base[axis] + moved[axis])
}

pub(crate) fn scalar(
    field: &Field,
    nodes: &[u64],
    weights: &Weights,
    display: VectorDisplay,
) -> f64 {
    evaluate_components(field.components, display, |component| {
        weights
            .iter()
            .map(|&(node, weight)| {
                let index = nodes[node] as usize * field.components + component;
                weight * field.values.value_f64(index).unwrap_or(f64::NAN)
            })
            .sum()
    })
}

pub(crate) fn cell_middle(cell_type: u8) -> Option<(&'static Element, Weights)> {
    let element = shape::element(cell_type).filter(|element| element.is_quadratic())?;
    let mut at = [0.0; 3];
    for corner in 0..element.corners {
        for (sum, part) in at.iter_mut().zip(element.node_place(corner)) {
            *sum += part / element.corners as f64;
        }
    }
    Some((element, weights_at(element, at)))
}

pub(crate) fn has_curves(cells: &CellBlock) -> bool {
    cells.types.iter().any(|&kind| shape::is_quadratic(kind))
}

fn normal_at(element: &Element, nodes: &[[f64; 3]], at: [f64; 3]) -> [f64; 3] {
    let [a, b, _] = element.tangents(nodes, at);
    let normal = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let length = normal[0].hypot(normal[1]).hypot(normal[2]);
    normal.map(|part| if length > 0.0 { part / length } else { 0.0 })
}

struct OutlineSide {
    ends: [[f64; 3]; 2],
    normal: [f64; 3],
    faces: u32,
    is_crease: bool,
}

pub(crate) fn outline(dataset: &Dataset, crease_degrees: f64) -> Vec<[[f64; 3]; 2]> {
    let cells = &dataset.cells;
    let faces = outer_faces(cells, 1, &|| false);
    let level = level_for(faces.len());
    let least_cosine = crease_degrees.to_radians().cos();
    let mut sides: HashMap<[EdgeKey; 2], OutlineSide> = HashMap::new();
    for face in &faces {
        let corners = corners_of(cells, face.cell as usize);
        let local = faces_of(cells.types[face.cell as usize])[face.face as usize];
        let nodes: Vec<u64> = local.iter().map(|&at| corners[at]).collect();
        let points: Vec<_> = nodes
            .iter()
            .map(|&node| dataset.points[node as usize])
            .collect();
        let Some(pattern) = Pattern::of_face(Element::face_type(local.len()), level) else {
            continue;
        };
        for side in &pattern.sides {
            let weights = side.places.map(|at| &pattern.split.places[at].weights);
            let mut key = weights.map(|weights| edge_key(&nodes, weights));
            key.sort_unstable();
            let normal = normal_at(pattern.element, &points, side.middle);
            sides
                .entry(key)
                .and_modify(|known| {
                    let cosine: f64 = (0..3).map(|axis| known.normal[axis] * normal[axis]).sum();
                    known.faces += 1;
                    known.is_crease |= cosine < least_cosine;
                })
                .or_insert_with(|| OutlineSide {
                    ends: weights.map(|weights| place(dataset, &nodes, weights)),
                    normal,
                    faces: 1,
                    is_crease: false,
                });
        }
    }
    let mut outline: Vec<_> = sides
        .into_iter()
        .filter(|(_, side)| side.faces != 2 || side.is_crease)
        .collect();
    outline.sort_unstable_by_key(|(key, _)| *key);
    outline.into_iter().map(|(_, side)| side.ends).collect()
}

pub(crate) fn count_faces(cells: &CellBlock, outer: usize) -> usize {
    outer
        + cells
            .types
            .iter()
            .filter(|kind| matches!(kind, 22 | 23 | 28))
            .count()
}

#[cfg(test)]
#[path = "curved_tests.rs"]
mod tests;
