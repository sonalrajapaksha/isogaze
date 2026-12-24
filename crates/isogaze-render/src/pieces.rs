use crate::{RenderTri, dot3};
use isogaze_core::Dataset;
use std::collections::HashMap;

const LEAST_COSINE: f32 = 0.82;

struct Side {
    cell: u32,
    normal: [f32; 3],
    is_inside: bool,
}

pub(crate) struct SidesInside(HashMap<[u32; 2], Side>);

impl SidesInside {
    pub(crate) fn of(dataset: &Dataset, triangles: &[RenderTri]) -> Option<Self> {
        let pieces_of = dataset.pieces_of.as_ref()?;
        let mut sides: HashMap<[u32; 2], Side> = HashMap::new();
        for triangle in triangles {
            let Some(&cell) = pieces_of.get(triangle.source_cell_id as usize) else {
                continue;
            };
            let normal = triangle.normal;
            for corner in 0..3 {
                let a = triangle.vertices[corner];
                let b = triangle.vertices[(corner + 1) % 3];
                sides
                    .entry([a.min(b), a.max(b)])
                    .and_modify(|side| {
                        side.is_inside =
                            side.cell == cell && dot3(side.normal, normal).abs() > LEAST_COSINE;
                    })
                    .or_insert(Side {
                        cell,
                        normal,
                        is_inside: false,
                    });
            }
        }
        Some(Self(sides))
    }

    pub(crate) fn contains(&self, a: u32, b: u32) -> bool {
        self.0
            .get(&[a.min(b), a.max(b)])
            .is_some_and(|side| side.is_inside)
    }
}
