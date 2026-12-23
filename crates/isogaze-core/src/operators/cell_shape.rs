use super::{HEX_EDGES, HEX_OUTWARD_FACES, VTK_HEXAHEDRON};
use crate::CellBlock;

const VTK_TETRA: u8 = 10;
const VTK_WEDGE: u8 = 13;
const VTK_PYRAMID: u8 = 14;

pub(super) struct CellShape {
    pub(super) edges: &'static [[usize; 2]],
    pub(super) faces: &'static [&'static [usize]],
}

const TETRA: CellShape = CellShape {
    edges: &[[0, 1], [1, 2], [2, 0], [0, 3], [1, 3], [2, 3]],
    faces: &[&[0, 2, 1], &[0, 1, 3], &[1, 2, 3], &[2, 0, 3]],
};

const HEXAHEDRON: CellShape = CellShape {
    edges: &HEX_EDGES,
    faces: &[
        &HEX_OUTWARD_FACES[0],
        &HEX_OUTWARD_FACES[1],
        &HEX_OUTWARD_FACES[2],
        &HEX_OUTWARD_FACES[3],
        &HEX_OUTWARD_FACES[4],
        &HEX_OUTWARD_FACES[5],
    ],
};

const WEDGE: CellShape = CellShape {
    edges: &[
        [0, 1],
        [1, 2],
        [2, 0],
        [3, 4],
        [4, 5],
        [5, 3],
        [0, 3],
        [1, 4],
        [2, 5],
    ],
    faces: &[
        &[0, 1, 2],
        &[3, 5, 4],
        &[0, 3, 4, 1],
        &[1, 4, 5, 2],
        &[2, 5, 3, 0],
    ],
};

const PYRAMID: CellShape = CellShape {
    edges: &[
        [0, 1],
        [1, 2],
        [2, 3],
        [3, 0],
        [0, 4],
        [1, 4],
        [2, 4],
        [3, 4],
    ],
    faces: &[
        &[0, 3, 2, 1],
        &[0, 1, 4],
        &[1, 2, 4],
        &[2, 3, 4],
        &[3, 0, 4],
    ],
};

pub(super) fn cell_shape(cell_type: u8) -> Option<&'static CellShape> {
    match cell_type {
        VTK_TETRA => Some(&TETRA),
        VTK_HEXAHEDRON => Some(&HEXAHEDRON),
        VTK_WEDGE => Some(&WEDGE),
        VTK_PYRAMID => Some(&PYRAMID),
        _ => None,
    }
}

pub(super) fn solid_cells(
    cells: &CellBlock,
) -> impl Iterator<Item = (usize, &'static CellShape, &[u64])> {
    let mut start = 0_usize;
    cells
        .types
        .iter()
        .zip(cells.offsets.iter())
        .enumerate()
        .filter_map(move |(cell_index, (&cell_type, &end))| {
            let corners = &cells.connectivity[start..end as usize];
            start = end as usize;
            cell_shape(cell_type).map(|shape| (cell_index, shape, corners))
        })
}
