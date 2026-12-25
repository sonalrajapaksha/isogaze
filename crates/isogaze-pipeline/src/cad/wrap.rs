use super::GeometryView;
use crate::{
    SolveError,
    geometry::{cross, norm, subtract},
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize)]
pub struct SurfaceWrap {
    pub filled_holes: usize,
    pub duplicate_triangles: usize,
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
        self.wrap(pitch_m, limit_m, triangle_budget, false)
    }

    pub fn wrap_openings(
        &self,
        pitch_m: f64,
        limit_m: f64,
        triangle_budget: usize,
    ) -> Result<SurfaceWrap, SolveError> {
        self.wrap(pitch_m, limit_m, triangle_budget, true)
    }

    fn wrap(
        &self,
        pitch_m: f64,
        limit_m: f64,
        triangle_budget: usize,
        repair: bool,
    ) -> Result<SurfaceWrap, SolveError> {
        let mut unique = std::collections::BTreeSet::new();
        let mut duplicate_triangles = 0;
        let mut filled_holes = 0;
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
                if repair {
                    let mut key = ids;
                    key.sort_unstable();
                    if !unique.insert(key) {
                        duplicate_triangles += 1;
                        continue;
                    }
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
        let mut cap_radius: f64 = 0.;
        if repair {
            let mut boundary = BTreeMap::new();
            for (&(i, j), &pair) in &edges {
                let (a, b) = match pair {
                    [1, 1] => continue,
                    [1, 0] => (i, j),
                    [0, 1] => (j, i),
                    _ => return Err(invalid()),
                };
                if boundary.insert(a, b).is_some() {
                    return Err(invalid());
                }
            }
            while let Some((&start, _)) = boundary.first_key_value() {
                let mut rim = vec![start];
                let mut current = start;
                loop {
                    current = boundary.remove(&current).ok_or_else(invalid)?;
                    if current == start {
                        break;
                    }
                    rim.push(current);
                }
                if rim.len() < 3 || triangles.len() + rim.len() > triangle_budget {
                    return Err(invalid());
                }
                let middle = crate::geometry::centroid(rim.iter().map(|&i| points[i]))
                    .ok_or_else(invalid)?;
                let radius = rim
                    .iter()
                    .map(|&i| norm(subtract(points[i], middle)))
                    .fold(0., f64::max);
                if !radius.is_finite() || radius + shift + self.deviation_m > limit_m {
                    return Err(SolveError::InvalidMesh(format!(
                        "Closing this hole needs a deviation allowance of at least {} m",
                        radius + shift + self.deviation_m
                    )));
                }
                let mut normal = None;
                let centre = points.len();
                for (&i, &j) in rim.iter().zip(rim.iter().cycle().skip(1)) {
                    let n = crate::geometry::unit(cross(
                        subtract(points[i], middle),
                        subtract(points[j], middle),
                    ))
                    .ok_or_else(invalid)?;
                    if normal.is_some_and(|first| crate::geometry::dot(first, n) < 0.999999) {
                        return Err(invalid());
                    }
                    normal = Some(n);
                    triangles.push([i, j, centre]);
                }
                points.push(middle);
                filled_holes += 1;
                for (&i, &j) in rim.iter().zip(rim.iter().cycle().skip(1)) {
                    edges.remove(&(i.min(j), i.max(j)));
                }
                cap_radius = cap_radius.max(radius);
            }
        }
        if triangles.is_empty() || edges.values().any(|&pair| pair != [1, 1]) {
            return Err(invalid());
        }
        let bound = shift + self.deviation_m + cap_radius;
        if bound > limit_m {
            return Err(SolveError::InvalidMesh(format!(
                "Wrap deviation bound {bound} m exceeds {limit_m} m"
            )));
        }
        Ok(SurfaceWrap {
            filled_holes,
            duplicate_triangles,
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
        let mut touching = view.faces[0].clone();
        for point in &mut touching.points_m {
            point[0] += 0.25;
        }
        touching.face = FaceId("other".into());
        view.faces.push(touching);
        assert!(view.outer_skin(0.25, 0.01, 1000).is_err());
        let skin = view.outer_skin(0.25, 3., 1000).unwrap();
        assert!(skin.deviation_bound_m > 0. && skin.deviation_bound_m < 3.);
        assert_eq!(skin.triangles.len() % 2, 0);
        view.faces.pop();
        view.faces[0].triangles.pop();
        assert!(view.wrap_seams(0.001, 0.0002, 4).is_err());
        view.faces[0].triangles.push([0, 2, 1]);
        assert!(view.wrap_openings(0.001, 0.1, 6).is_err());
        let filled = view.wrap_openings(0.001, 0.9, 6).unwrap();
        assert_eq!((filled.filled_holes, filled.duplicate_triangles), (1, 1));
        assert_eq!(filled.triangles.len(), 6);
        assert!(filled.deviation_bound_m < 0.9);
    }
}
