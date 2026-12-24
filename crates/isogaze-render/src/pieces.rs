use crate::{
    RenderTri, dot3,
    outer_faces::{OuterFace, corners_of, faces_of},
};
use isogaze_core::{CellBlock, Dataset};
use std::collections::{HashMap, HashSet};

const LEAST_COSINE: f32 = 0.82;

fn sorted<const N: usize>(mut nodes: [u64; N]) -> [u64; N] {
    nodes.sort_unstable();
    nodes
}

pub(crate) fn without_halved_faces(cells: &CellBlock, faces: Vec<OuterFace>) -> Vec<OuterFace> {
    let nodes_of = |face: &OuterFace| {
        let corners = corners_of(cells, face.cell as usize);
        faces_of(cells.types[face.cell as usize])[face.face as usize]
            .iter()
            .map(|&at| corners[at])
            .collect::<Vec<_>>()
    };
    let halves: HashMap<[u64; 3], usize> = faces
        .iter()
        .enumerate()
        .filter_map(|(index, face)| Some((sorted(nodes_of(face).try_into().ok()?), index)))
        .collect();
    let mut is_inside = vec![false; faces.len()];
    for (index, face) in faces.iter().enumerate() {
        let Ok([a, b, c, d]) = <[u64; 4]>::try_from(nodes_of(face)) else {
            continue;
        };
        for pair in [[[a, b, c], [a, c, d]], [[a, b, d], [b, c, d]]] {
            if let [Some(&one), Some(&other)] = pair.map(|half| halves.get(&sorted(half))) {
                for hidden in [index, one, other] {
                    is_inside[hidden] = true;
                }
            }
        }
    }
    let mut is_inside = is_inside.into_iter();
    let mut faces = faces;
    faces.retain(|_| !is_inside.next().unwrap_or(false));
    faces
}

struct Side {
    ends: [u32; 2],
    cell: u32,
    normal: [f32; 3],
}

pub(crate) struct SidesInside(HashSet<[u32; 2]>);

fn is_inside_one_face(around: &[Side]) -> bool {
    around.iter().all(|side| side.cell == around[0].cell)
        && around.iter().enumerate().any(|(index, side)| {
            around[..index]
                .iter()
                .any(|other| dot3(side.normal, other.normal).abs() > LEAST_COSINE)
        })
}

impl SidesInside {
    pub(crate) fn of(dataset: &Dataset, triangles: &[RenderTri]) -> Option<Self> {
        let pieces_of = dataset.pieces_of.as_ref()?;
        let mut sides = Vec::with_capacity(3 * triangles.len());
        for triangle in triangles {
            let Some(&cell) = pieces_of.get(triangle.source_cell_id as usize) else {
                continue;
            };
            sides.extend((0..3).map(|corner| {
                let a = triangle.vertices[corner];
                let b = triangle.vertices[(corner + 1) % 3];
                Side {
                    ends: [a.min(b), a.max(b)],
                    cell,
                    normal: triangle.normal,
                }
            }));
        }
        sides.sort_unstable_by_key(|side| side.ends);
        Some(Self(
            sides
                .chunk_by(|a, b| a.ends == b.ends)
                .filter(|around| is_inside_one_face(around))
                .map(|around| around[0].ends)
                .collect(),
        ))
    }

    pub(crate) fn contains(&self, a: u32, b: u32) -> bool {
        self.0.contains(&[a.min(b), a.max(b)])
    }
}
