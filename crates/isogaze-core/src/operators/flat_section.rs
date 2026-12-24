use super::derived::{Blend, DerivedMesh, POLYLINE, VERTEX, cell_corners};
use crate::{Dataset, shape::element};
use std::collections::HashSet;

#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, serde::Deserialize, serde::Serialize,
)]
pub(super) enum Dimension {
    Points,
    Lines,
    Surfaces,
    Solids,
}

pub(super) fn cell_dimension(cell_type: u8) -> Dimension {
    match cell_type {
        VERTEX => Dimension::Points,
        POLYLINE => Dimension::Lines,
        _ => match element(cell_type).map(|element| element.dimension) {
            Some(1) => Dimension::Lines,
            Some(2) => Dimension::Surfaces,
            _ => Dimension::Solids,
        },
    }
}

pub(super) fn dimension(dataset: &Dataset) -> Option<Dimension> {
    dataset
        .cells
        .types
        .iter()
        .map(|&kind| cell_dimension(kind))
        .max()
}

pub(super) struct FlatSection {
    pub(super) mesh: DerivedMesh,
    pub(super) lies_in_level: bool,
}

pub(super) fn flat_section(
    dataset: &Dataset,
    of: Dimension,
    levels: &[f64],
    tolerance: f64,
    splits_quads: bool,
) -> FlatSection {
    let mut mesh = DerivedMesh::default();
    let mut seen = HashSet::new();
    let mut lies_in_level = false;
    let on_level = |corner: u64| levels[corner as usize].abs() <= tolerance;
    for (cell, &kind) in dataset.cells.types.iter().enumerate() {
        if cell_dimension(kind) != of {
            continue;
        }
        let corners = cell_corners(&dataset.cells, cell);
        if of == Dimension::Lines {
            for segment in corners.windows(2) {
                if segment.iter().all(|&corner| on_level(corner)) {
                    lies_in_level = true;
                    continue;
                }
                for blend in crossings(segment, levels, tolerance, false) {
                    let id = mesh.point(blend);
                    if seen.insert([id, id]) {
                        mesh.cell(VERTEX, &[id], cell);
                    }
                }
            }
            continue;
        }
        if corners.iter().all(|&corner| on_level(corner)) {
            lies_in_level = true;
            continue;
        }
        let whole = crossings(corners, levels, tolerance, true);
        if corners.len() == 3 || (whole.len() <= 2 && !splits_quads) {
            add_line(&mut mesh, &mut seen, &whole, cell);
        } else {
            for half in quad_halves(corners) {
                let blends = crossings(&half, levels, tolerance, true);
                add_line(&mut mesh, &mut seen, &blends, cell);
            }
        }
    }
    FlatSection {
        mesh,
        lies_in_level,
    }
}

pub(super) fn quad_halves(corners: &[u64]) -> [[u64; 3]; 2] {
    let first = (0..4).min_by_key(|&index| corners[index]).unwrap_or(0);
    let around = |step: usize| corners[(first + step) % 4];
    [
        [around(0), around(1), around(2)],
        [around(0), around(2), around(3)],
    ]
}

fn add_line(
    mesh: &mut DerivedMesh,
    seen: &mut HashSet<[u64; 2]>,
    blends: &[Blend],
    source_cell: usize,
) {
    if let [from, to] = blends {
        let (from, to) = (mesh.point(*from), mesh.point(*to));
        if from != to && seen.insert([from.min(to), from.max(to)]) {
            mesh.cell(POLYLINE, &[from, to], source_cell);
        }
    }
}

fn crossings(corners: &[u64], levels: &[f64], tolerance: f64, closed: bool) -> Vec<Blend> {
    let mut found = Vec::with_capacity(2);
    for (index, &corner) in corners.iter().enumerate() {
        let level = levels[corner as usize];
        if level.abs() <= tolerance {
            found.push(Blend::vertex(corner));
        }
        let next = match corners.get(index + 1) {
            Some(&next) => next,
            None if closed => corners[0],
            None => continue,
        };
        let next_level = levels[next as usize];
        if (level > tolerance && next_level < -tolerance)
            || (level < -tolerance && next_level > tolerance)
        {
            found.push(Blend::between(corner, next, level / (level - next_level)));
        }
    }
    found
}
