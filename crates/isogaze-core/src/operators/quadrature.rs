use super::{
    add,
    cell_probe::shape_functions,
    cross,
    curved::curved_element,
    curved_samples::rule,
    derived::cell_corners,
    dot,
    flat_section::{Dimension, cell_dimension},
    norm, scale, sub,
};
use crate::{
    Dataset,
    shape::{Element, MAX_NODES},
};

const GAUSS: [f64; 2] = [0.211_324_865_405_187_13, 0.788_675_134_594_812_9];
const TRIANGLE_MIDDLES: [[f64; 2]; 3] = [[0.5, 0.0], [0.5, 0.5], [0.0, 0.5]];

pub(crate) struct Sample<'a> {
    pub(crate) nodes: &'a [(u64, f64)],
    pub(crate) size: f64,
    pub(crate) area_vector: [f64; 3],
}

pub(crate) fn sample_cell(dataset: &Dataset, cell: usize, mut visit: impl FnMut(Sample<'_>)) {
    let ids = cell_corners(&dataset.cells, cell);
    let at = |id: u64| dataset.points[id as usize];
    if let Some(element) = curved_element(dataset.cells.types[cell]) {
        return sample_curved(element, ids, at, visit);
    }
    match cell_dimension(dataset.cells.types[cell]) {
        Dimension::Points => {}
        Dimension::Lines => {
            for ends in ids.windows(2) {
                visit(Sample {
                    nodes: &[(ends[0], 0.5), (ends[1], 0.5)],
                    size: norm(sub(at(ends[1]), at(ends[0]))),
                    area_vector: [0.0; 3],
                });
            }
        }
        Dimension::Surfaces if ids.len() == 3 => {
            let [a, b, c] = [at(ids[0]), at(ids[1]), at(ids[2])];
            let area_vector = scale(cross(sub(b, a), sub(c, a)), 0.5);
            visit(Sample {
                nodes: &[ids[0], ids[1], ids[2]].map(|id| (id, 1.0 / 3.0)),
                size: norm(area_vector),
                area_vector,
            });
        }
        Dimension::Surfaces => {
            for r in GAUSS {
                for s in GAUSS {
                    let (weights, slopes) = shape_functions(8, [r, s, 0.0]);
                    let along = |direction: usize| {
                        (0..4).fold([0.0; 3], |sum, corner| {
                            add(sum, scale(at(ids[corner]), slopes[corner][direction]))
                        })
                    };
                    let area_vector = scale(cross(along(0), along(1)), 0.25);
                    let nodes: [(u64, f64); 4] =
                        std::array::from_fn(|corner| (ids[corner], weights[corner]));
                    visit(Sample {
                        nodes: &nodes,
                        size: norm(area_vector),
                        area_vector,
                    });
                }
            }
        }
        Dimension::Solids => sample_solid(ids, at, visit),
    }
}

pub(super) fn sample_curved(
    element: &'static Element,
    ids: &[u64],
    at: impl Fn(u64) -> [f64; 3],
    mut visit: impl FnMut(Sample<'_>),
) {
    let origin = at(ids[0]);
    let rule = rule(element);
    let samples: Vec<([f64; 3], f64)> = rule
        .iter()
        .map(|(functions, weight)| {
            let mut along = [[0.0; 3]; 3];
            for (&id, slope) in ids.iter().zip(functions.slopes) {
                let arm = sub(at(id), origin);
                for (tangent, part) in along.iter_mut().zip(slope) {
                    *tangent = add(*tangent, scale(arm, part));
                }
            }
            let [a, b, c] = along;
            match element.dimension {
                1 => ([0.0; 3], weight * norm(a)),
                2 => {
                    let area_vector = scale(cross(a, b), *weight);
                    (area_vector, norm(area_vector))
                }
                _ => ([0.0; 3], weight * dot(cross(a, b), c)),
            }
        })
        .collect();
    let total: f64 = samples.iter().map(|(_, size)| size).sum();
    let side = if total < 0.0 { -1.0 } else { 1.0 };
    let mut nodes = [(0_u64, 0.0_f64); MAX_NODES];
    for ((area_vector, size), (functions, _)) in samples.into_iter().zip(rule) {
        for ((node, &id), weight) in nodes.iter_mut().zip(ids).zip(functions.weights) {
            *node = (id, weight);
        }
        visit(Sample {
            nodes: &nodes[..ids.len()],
            size: side * size,
            area_vector,
        });
    }
}

fn sample_solid(ids: &[u64], at: impl Fn(u64) -> [f64; 3], mut visit: impl FnMut(Sample<'_>)) {
    let count = ids.len();
    let mut places = [([0.0; 3], 0.0); 8];
    let used = match count {
        4 => {
            places[0] = ([0.25; 3], 1.0 / 6.0);
            1
        }
        6 => {
            for (index, place) in places[..6].iter_mut().enumerate() {
                let [r, s] = TRIANGLE_MIDDLES[index % 3];
                *place = ([r, s, GAUSS[index / 3]], 1.0 / 12.0);
            }
            6
        }
        _ => {
            for (index, place) in places.iter_mut().enumerate() {
                let along = |axis: usize| GAUSS[(index >> axis) & 1];
                *place = ([along(0), along(1), along(2)], 0.125);
            }
            8
        }
    };
    let origin = at(ids[0]);
    let mut samples = [([(0_u64, 0.0_f64); 8], 0.0_f64); 8];
    for (sample, (place, weight)) in samples.iter_mut().zip(&places[..used]) {
        let (weights, slopes) = shape_functions(count, *place);
        let along = |direction: usize| {
            ids.iter().zip(&slopes).fold([0.0; 3], |sum, (&id, slope)| {
                add(sum, scale(sub(at(id), origin), slope[direction]))
            })
        };
        sample.1 = weight * dot(cross(along(0), along(1)), along(2));
        for (corner, &id) in ids.iter().enumerate() {
            sample.0[corner] = (id, weights[corner]);
        }
    }
    let total: f64 = samples[..used].iter().map(|(_, size)| size).sum();
    let side = if total < 0.0 { -1.0 } else { 1.0 };
    for (nodes, size) in &samples[..used] {
        visit(Sample {
            nodes: &nodes[..count],
            size: side * size,
            area_vector: [0.0; 3],
        });
    }
}

pub(super) fn cell_centre(dataset: &Dataset, cell: usize) -> [f64; 3] {
    let ids = cell_corners(&dataset.cells, cell);
    let origin = dataset.points[ids[0] as usize];
    let mut size = 0.0;
    let mut moment = [0.0; 3];
    sample_cell(dataset, cell, |sample| {
        size += sample.size;
        for &(id, weight) in sample.nodes {
            let arm = sub(dataset.points[id as usize], origin);
            moment = add(moment, scale(arm, weight * sample.size));
        }
    });
    if size > 0.0 {
        add(origin, scale(moment, 1.0 / size))
    } else {
        let sum = ids.iter().fold([0.0; 3], |sum, &id| {
            add(sum, sub(dataset.points[id as usize], origin))
        });
        add(origin, scale(sum, 1.0 / ids.len() as f64))
    }
}
