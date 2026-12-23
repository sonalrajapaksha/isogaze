use crate::{RenderSnapshot, dot3, norm3};
use std::{collections::HashMap, sync::Arc};

const CREASE_DEGREES: f32 = 35.0;
pub const MOST_SMOOTH_TRIANGLES: usize = 2_000_000;

fn sign(value: f32) -> f32 {
    if value < 0.0 { -1.0 } else { 1.0 }
}

pub(crate) fn pack_normal([x, y, z]: [f32; 3]) -> u32 {
    let length = x.abs() + y.abs() + z.abs();
    if length == 0.0 {
        return 0;
    }
    let (mut u, mut v) = (x / length, y / length);
    if z < 0.0 {
        (u, v) = ((1.0 - v.abs()) * sign(u), (1.0 - u.abs()) * sign(v));
    }
    let part = |share: f32| ((share.clamp(-1.0, 1.0) * 32767.0).round() as i16) as u16 as u32;
    part(u) | part(v) << 16
}

pub(crate) fn unpack_normal(packed: u32) -> [f32; 3] {
    let part = |bits: u32| f32::from(bits as u16 as i16) / 32767.0;
    let (u, v) = (part(packed & 0xffff), part(packed >> 16));
    let z = 1.0 - u.abs() - v.abs();
    let fold = (-z).max(0.0);
    norm3([u - fold * sign(u), v - fold * sign(v), z])
}

fn angle([a, b, c]: [[f32; 3]; 3]) -> f32 {
    let side = |end: [f32; 3]| norm3(std::array::from_fn(|axis| end[axis] - a[axis]));
    dot3(side(b), side(c)).clamp(-1.0, 1.0).acos()
}

impl RenderSnapshot {
    pub fn with_smooth_normals(self: Arc<Self>) -> Arc<Self> {
        if self.triangles.len() > MOST_SMOOTH_TRIANGLES || self.smooth_normals.is_some() {
            return self;
        }
        let normals = self.corner_normals();
        let mut snapshot = Arc::unwrap_or_clone(self);
        snapshot.smooth_normals = Some(Arc::new(normals));
        Arc::new(snapshot)
    }

    fn corner_normals(&self) -> Vec<[u32; 3]> {
        let mut known: HashMap<[u32; 3], u32> = HashMap::with_capacity(self.vertices.len());
        let place: Vec<u32> = self
            .vertices
            .iter()
            .map(|vertex| {
                let next = known.len() as u32;
                *known
                    .entry(vertex.map(|part| (part + 0.0).to_bits()))
                    .or_insert(next)
            })
            .collect();
        let mut starts = vec![0_u32; known.len() + 1];
        for triangle in &self.triangles {
            for vertex in triangle.vertices {
                starts[place[vertex as usize] as usize + 1] += 1;
            }
        }
        for index in 1..starts.len() {
            starts[index] += starts[index - 1];
        }
        let mut next = starts.clone();
        let mut around = vec![(0_u32, 0.0_f32); 3 * self.triangles.len()];
        for (index, triangle) in self.triangles.iter().enumerate() {
            let corners = triangle
                .vertices
                .map(|vertex| self.vertices[vertex as usize]);
            for corner in 0..3 {
                let slot = &mut next[place[triangle.vertices[corner] as usize] as usize];
                let turned = std::array::from_fn(|step| corners[(corner + step) % 3]);
                around[*slot as usize] = (index as u32, angle(turned));
                *slot += 1;
            }
        }
        let least = CREASE_DEGREES.to_radians().cos();
        self.triangles
            .iter()
            .map(|triangle| {
                triangle.vertices.map(|vertex| {
                    let at = place[vertex as usize] as usize;
                    let mut sum = [0.0_f32; 3];
                    for &(other, weight) in &around[starts[at] as usize..starts[at + 1] as usize] {
                        let other = &self.triangles[other as usize];
                        let along = dot3(other.normal, triangle.normal);
                        if other.layer == triangle.layer && along.abs() >= least {
                            for (sum, part) in sum.iter_mut().zip(other.normal) {
                                *sum += weight * sign(along) * part;
                            }
                        }
                    }
                    let is_plain = sum.iter().all(|&part| part == 0.0);
                    pack_normal(if is_plain {
                        triangle.normal
                    } else {
                        norm3(sum)
                    })
                })
            })
            .collect()
    }

    pub(crate) fn normal_at(&self, triangle: usize, weights: [f32; 3]) -> [f32; 3] {
        let Some(normals) = &self.smooth_normals else {
            return self.triangles[triangle].normal;
        };
        let corners = normals[triangle].map(unpack_normal);
        norm3(std::array::from_fn(|axis| {
            (0..3)
                .map(|corner| weights[corner] * corners[corner][axis])
                .sum()
        }))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{ColorMap, RenderQuality, VectorDisplay, outer_faces::tests::box_of_hexahedra};
    use isogaze_core::{CellBlock, Dataset};

    pub(crate) fn plain(dataset: Dataset) -> Arc<RenderSnapshot> {
        RenderSnapshot::build(
            Arc::new(dataset),
            None,
            1,
            RenderQuality::Exact,
            None,
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        )
    }

    pub(crate) fn sphere(rings: usize, scale: f64) -> Dataset {
        let around = 2 * rings;
        let mut points = Vec::new();
        for ring in 0..=rings {
            for turn in 0..around {
                let tilt = std::f64::consts::PI * ring as f64 / rings as f64;
                let angle = std::f64::consts::PI * turn as f64 / rings as f64;
                points.push(
                    [
                        tilt.sin() * angle.cos(),
                        tilt.sin() * angle.sin(),
                        tilt.cos(),
                    ]
                    .map(|part| part * scale),
                );
            }
        }
        let mut connectivity = Vec::new();
        for ring in 0..rings {
            for turn in 0..around {
                let next = (turn + 1) % around;
                let at = |ring: usize, turn: usize| (ring * around + turn) as u64;
                if ring > 0 {
                    connectivity.extend([at(ring, turn), at(ring + 1, turn), at(ring, next)]);
                }
                if ring + 1 < rings {
                    connectivity.extend([at(ring, next), at(ring + 1, turn), at(ring + 1, next)]);
                }
            }
        }
        let cells = connectivity.len() / 3;
        Dataset::new(
            1,
            points,
            CellBlock {
                types: vec![5; cells].into(),
                offsets: (1..=cells).map(|cell| 3 * cell as u64).collect(),
                connectivity: connectivity.into(),
            },
            Vec::new(),
        )
        .unwrap()
    }

    #[test]
    fn packed_normals_keep_their_direction() {
        for index in 0..2000 {
            let turn = index as f32 * 2.399_963;
            let z = 1.0 - (2 * index + 1) as f32 / 2000.0;
            let flat = (1.0 - z * z).sqrt();
            let normal = [flat * turn.cos(), flat * turn.sin(), z];
            let back = unpack_normal(pack_normal(normal));
            assert!(dot3(back, normal) > 0.999_999, "{normal:?} {back:?}");
        }
    }

    #[test]
    fn a_ball_is_smooth_at_every_size_and_a_box_keeps_its_creases() {
        for scale in [1e-6, 1.0, 1e3] {
            let ball = plain(sphere(24, scale)).with_smooth_normals();
            let normals = ball.smooth_normals.as_ref().unwrap();
            let mut total = 0.0;
            for (triangle, corners) in ball.triangles.iter().zip(normals.iter()) {
                for (vertex, &packed) in triangle.vertices.iter().zip(corners) {
                    let outward = norm3(ball.vertices[*vertex as usize]);
                    let along = dot3(unpack_normal(packed), outward).abs();
                    assert!(along > 0.9975, "{scale} {along}");
                    total += along / (3 * normals.len()) as f32;
                }
            }
            assert!(total > 0.9998, "{scale} {total}");
            let cube = plain(box_of_hexahedra([3, 3, 3], scale)).with_smooth_normals();
            let normals = cube.smooth_normals.as_ref().unwrap();
            for (triangle, corners) in cube.triangles.iter().zip(normals.iter()) {
                for &packed in corners {
                    assert!(dot3(unpack_normal(packed), triangle.normal) > 0.999_999);
                }
            }
        }
    }
}
