use crate::{RenderTri, dot3};
use isogaze_core::Dataset;
use std::collections::HashSet;

const LEAST_COSINE: f32 = 0.82;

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
