use isogaze_core::CellBlock;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

const FACES_PER_BAND: usize = 1_000_000;
const MOST_THREADS: usize = 4;
const NO_CORNER: u32 = u32::MAX;

const TETRA: &[&[usize]] = &[&[0, 2, 1], &[0, 1, 3], &[1, 2, 3], &[2, 0, 3]];
const HEXAHEDRON: &[&[usize]] = &[
    &[0, 3, 2, 1],
    &[4, 5, 6, 7],
    &[0, 1, 5, 4],
    &[3, 7, 6, 2],
    &[0, 4, 7, 3],
    &[1, 2, 6, 5],
];
const WEDGE: &[&[usize]] = &[
    &[0, 1, 2],
    &[3, 5, 4],
    &[0, 3, 4, 1],
    &[1, 4, 5, 2],
    &[2, 5, 3, 0],
];
const PYRAMID: &[&[usize]] = &[
    &[0, 3, 2, 1],
    &[0, 1, 4],
    &[1, 2, 4],
    &[2, 3, 4],
    &[3, 0, 4],
];

pub(crate) fn faces_of(cell_type: u8) -> &'static [&'static [usize]] {
    match cell_type {
        10 => TETRA,
        12 => HEXAHEDRON,
        13 => WEDGE,
        14 => PYRAMID,
        _ => &[],
    }
}

pub(crate) fn corners_of(cells: &CellBlock, cell: usize) -> &[u64] {
    let start = cell
        .checked_sub(1)
        .map_or(0, |before| cells.offsets[before] as usize);
    &cells.connectivity[start..cells.offsets[cell] as usize]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct OuterFace {
    pub(crate) cell: u32,
    pub(crate) face: u8,
}

pub(crate) fn outer_faces(
    cells: &CellBlock,
    stride: usize,
    is_stopped: &(dyn Fn() -> bool + Sync),
) -> Vec<OuterFace> {
    let stride = stride.max(1);
    let face_count: usize = cells
        .types
        .iter()
        .step_by(stride)
        .map(|&cell_type| faces_of(cell_type).len())
        .sum();
    if face_count == 0 {
        return Vec::new();
    }
    outer_faces_in_bands(
        cells,
        stride,
        face_count.div_ceil(FACES_PER_BAND),
        is_stopped,
    )
}

fn outer_faces_in_bands(
    cells: &CellBlock,
    stride: usize,
    bands: usize,
    is_stopped: &(dyn Fn() -> bool + Sync),
) -> Vec<OuterFace> {
    let point_end = cells
        .connectivity
        .iter()
        .max()
        .map_or(0, |&last| last as usize + 1);
    let band_size = point_end.div_ceil(bands).max(1);
    let next_band = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    let work = || {
        loop {
            let band = next_band.fetch_add(1, Ordering::Relaxed);
            if band >= bands || is_stopped() {
                break;
            }
            let faces = unshared_faces(
                cells,
                stride,
                (band * band_size) as u64..((band + 1) * band_size) as u64,
            );
            found
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(faces);
        }
    };
    if bands == 1 {
        work();
    } else {
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(MOST_THREADS);
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(work);
            }
        });
    }
    let mut faces = found
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    faces.sort_unstable();
    faces
}

fn unshared_faces(
    cells: &CellBlock,
    stride: usize,
    lowest_corners: std::ops::Range<u64>,
) -> Vec<OuterFace> {
    let mut faces: Vec<([u32; 4], OuterFace)> = Vec::new();
    for cell in (0..cells.types.len()).step_by(stride) {
        let shape = faces_of(cells.types[cell]);
        if shape.is_empty() {
            continue;
        }
        let corners = corners_of(cells, cell);
        for (face, local) in shape.iter().enumerate() {
            let lowest = local.iter().fold(u64::MAX, |low, &at| low.min(corners[at]));
            if !lowest_corners.contains(&lowest) {
                continue;
            }
            let mut key = [NO_CORNER; 4];
            for (slot, &at) in key.iter_mut().zip(*local) {
                *slot = corners[at] as u32;
            }
            key.sort_unstable();
            faces.push((
                key,
                OuterFace {
                    cell: cell as u32,
                    face: face as u8,
                },
            ));
        }
    }
    faces.sort_unstable();
    faces
        .chunk_by(|a, b| a.0 == b.0)
        .filter(|group| group.len() == 1)
        .map(|group| group[0].1)
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use isogaze_core::Dataset;

    pub(crate) fn box_of_hexahedra(count: [usize; 3], size: f64) -> Dataset {
        let side = count.map(|cells| cells + 1);
        let at = |x: usize, y: usize, z: usize| (x + side[0] * (y + side[1] * z)) as u64;
        let mut points = Vec::with_capacity(side.iter().product());
        for z in 0..side[2] {
            for y in 0..side[1] {
                for x in 0..side[0] {
                    points.push([x as f64 * size, y as f64 * size, z as f64 * size]);
                }
            }
        }
        let mut connectivity = Vec::new();
        for z in 0..count[2] {
            for y in 0..count[1] {
                for x in 0..count[0] {
                    connectivity.extend([
                        at(x, y, z),
                        at(x + 1, y, z),
                        at(x + 1, y + 1, z),
                        at(x, y + 1, z),
                        at(x, y, z + 1),
                        at(x + 1, y, z + 1),
                        at(x + 1, y + 1, z + 1),
                        at(x, y + 1, z + 1),
                    ]);
                }
            }
        }
        let cells = count.iter().product::<usize>();
        Dataset::new(
            1,
            points,
            CellBlock {
                types: vec![12; cells].into(),
                offsets: (1..=cells as u64).map(|cell| cell * 8).collect(),
                connectivity: connectivity.into(),
            },
            Vec::new(),
        )
        .unwrap()
    }

    #[test]
    fn a_box_keeps_only_its_six_sides_for_any_number_of_bands() {
        let mesh = box_of_hexahedra([7, 5, 3], 1.0);
        let expected = 2 * (7 * 5 + 5 * 3 + 3 * 7);
        let whole = outer_faces(&mesh.cells, 1, &|| false);
        assert_eq!(whole.len(), expected);
        for bands in [2, 7, 40] {
            assert_eq!(
                outer_faces_in_bands(&mesh.cells, 1, bands, &|| false),
                whole
            );
        }
    }

    #[test]
    fn a_face_between_different_shapes_is_inside() {
        let cells = CellBlock {
            types: vec![12, 14, 10].into(),
            offsets: vec![8, 13, 17].into(),
            connectivity: vec![0, 1, 2, 3, 4, 5, 6, 7, 4, 5, 6, 7, 8, 5, 6, 8, 9].into(),
        };
        assert_eq!(outer_faces(&cells, 1, &|| false).len(), 6 + 5 + 4 - 4);
    }
}
