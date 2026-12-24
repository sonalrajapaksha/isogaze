use super::GeometryView;
use crate::{
    SolveError,
    geometry::{cross, norm, subtract},
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize)]
pub struct SurfaceWrap {
    pub points_m: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
    pub maximum_vertex_shift_m: f64,
    pub deviation_bound_m: f64,
    pub source_sha256: String,
}

impl GeometryView {
    pub fn wrap_seams(
        &self,
        pitch_m: f64,
        limit_m: f64,
        triangle_budget: usize,
    ) -> Result<SurfaceWrap, SolveError> {
        let invalid = || {
            SolveError::InvalidMesh("A seam wrap needs a positive grid pitch, a finite deviation limit and a nondegenerate closed oriented surface after welding".into())
        };
        if !pitch_m.is_finite()
            || pitch_m <= 0.
            || !limit_m.is_finite()
            || limit_m < 0.
            || !self.deviation_m.is_finite()
            || self.deviation_m < 0.
        {
            return Err(invalid());
        }
        let mut points = vec![];
        let mut indices = BTreeMap::new();
        let mut triangles = vec![];
        let mut edges = BTreeMap::new();
        let mut shift: f64 = 0.;
        for face in &self.faces {
            for triangle in &face.triangles {
                if triangles.len() >= triangle_budget {
                    return Err(SolveError::InvalidMesh(
                        "Surface wrap exceeds triangle budget".into(),
                    ));
                }
                let mut ids = [0; 3];
                for (i, &local) in triangle.iter().enumerate() {
                    let p = *face.points_m.get(local as usize).ok_or_else(invalid)?;
                    let grid = p.map(|x| (x / pitch_m).round());
                    if grid.iter().any(|x| !x.is_finite() || x.abs() > 4.5e15) {
                        return Err(invalid());
                    }
                    let q = grid.map(|x| x * pitch_m);
                    let distance = norm(subtract(q, p));
                    if !distance.is_finite() {
                        return Err(invalid());
                    }
                    shift = shift.max(distance);
                    ids[i] = *indices.entry(grid.map(|x| x as i64)).or_insert_with(|| {
                        points.push(q);
                        points.len() - 1
                    });
                }
                let [a, b, c] = ids;
                let area = norm(cross(
                    subtract(points[b], points[a]),
                    subtract(points[c], points[a]),
                ));
                if !area.is_finite() || area <= 0. {
                    return Err(invalid());
                }
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let pair = edges.entry((u.min(v), u.max(v))).or_insert([0u8; 2]);
                    let count = &mut pair[usize::from(u < v)];
                    if *count != 0 {
                        return Err(invalid());
                    }
                    *count = 1;
                }
                triangles.push(ids);
            }
        }
        if triangles.is_empty() || edges.values().any(|&pair| pair != [1, 1]) {
            return Err(invalid());
        }
        let bound = shift + self.deviation_m;
        if bound > limit_m {
            return Err(SolveError::InvalidMesh(format!(
                "Wrap deviation bound {bound} m exceeds {limit_m} m"
            )));
        }
        Ok(SurfaceWrap {
            points_m: points,
            triangles,
            maximum_vertex_shift_m: shift,
            deviation_bound_m: bound,
            source_sha256: self.source_sha256.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FaceId, FaceView};

    #[test]
    fn welds_a_cracked_tetrahedron_with_a_measured_limit() {
        let mut view = GeometryView {
            version: 1,
            source_sha256: "a".repeat(64),
            deviation_m: 0.00001,
            edges: vec![],
            faces: vec![FaceView {
                face: FaceId("skin".into()),
                points_m: vec![
                    [0.; 3],
                    [1., 0., 0.],
                    [0., 1., 0.],
                    [0., 0., 1.],
                    [0.0001, 0., 0.],
                ],
                triangles: vec![[0, 2, 1], [4, 1, 3], [0, 3, 2], [1, 2, 3]],
            }],
        };
        let wrap = view.wrap_seams(0.001, 0.0002, 4).unwrap();
        assert_eq!(wrap.points_m.len(), 4);
        assert!((wrap.deviation_bound_m - 0.00011).abs() < 1e-12);
        assert!(view.wrap_seams(0.001, 0.0001, 4).is_err());
        view.faces[0].triangles.pop();
        assert!(view.wrap_seams(0.001, 0.0002, 4).is_err());
    }
}
