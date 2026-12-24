use super::{GeometryView, SurfaceWrap};
use crate::{
    SolveError,
    geometry::{add, bounds, cross, dot, norm, scale, subtract},
};
use std::collections::BTreeMap;

const WORK_LIMIT: usize = 20_000_000;

fn winding(point: [f64; 3], source: &SurfaceWrap) -> f64 {
    source
        .triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|index| subtract(source.points_m[index], point));
            let [u, v, w] = [a, b, c].map(norm);
            let signed = dot(a, cross(b, c));
            let denominator = u * v * w + dot(a, b) * w + dot(a, c) * v + dot(b, c) * u;
            2. * signed.atan2(denominator)
        })
        .sum::<f64>()
        .abs()
        / (4. * std::f64::consts::PI)
}

fn distance_bound(points: &[[f64; 3]], triangles: &[[usize; 3]], target: &[[f64; 3]]) -> f64 {
    let nearest = points
        .iter()
        .map(|&p| {
            target
                .iter()
                .map(|&q| norm(subtract(p, q)))
                .fold(f64::INFINITY, f64::min)
        })
        .fold(0., f64::max);
    let diameter = triangles
        .iter()
        .map(|&[a, b, c]| {
            [(a, b), (b, c), (c, a)]
                .map(|(i, j)| norm(subtract(points[i], points[j])))
                .into_iter()
                .fold(0., f64::max)
        })
        .fold(0., f64::max);
    nearest + diameter
}

impl GeometryView {
    pub fn outer_skin(
        &self,
        spacing_m: f64,
        limit_m: f64,
        budget: usize,
    ) -> Result<SurfaceWrap, SolveError> {
        let reject = || {
            SolveError::InvalidMesh("The winding grid is ambiguous, empty, nonmanifold or beyond its bounded work allowance".into())
        };
        if !spacing_m.is_finite()
            || spacing_m <= 0.
            || !limit_m.is_finite()
            || limit_m <= 0.
            || budget == 0
        {
            return Err(reject());
        }
        let source = self.wrap_openings(spacing_m / 1000., limit_m, budget)?;
        let (low, high) = bounds(&source.points_m).ok_or_else(reject)?;
        let span = subtract(high, low).map(|x| (x / spacing_m).ceil() as usize);
        let count = span
            .iter()
            .try_fold(1usize, |a, &n| a.checked_mul(n))
            .ok_or_else(reject)?;
        if count == 0 || count > budget || count > WORK_LIMIT / source.triangles.len() {
            return Err(reject());
        }
        let coordinate = |index: [usize; 3]| add(low, scale(index.map(|i| i as f64), spacing_m));
        let mut occupied = std::collections::BTreeSet::new();
        for i in 0..span[0] {
            for j in 0..span[1] {
                for k in 0..span[2] {
                    let id = [i, j, k];
                    let centre = add(coordinate(id), [spacing_m / 2.; 3]);
                    let turns = winding(centre, &source);
                    if !turns.is_finite() || (turns - 0.5).abs() < 1e-8 {
                        return Err(reject());
                    }
                    if turns > 0.5 {
                        occupied.insert(id);
                    }
                }
            }
        }
        let mut vertices = Vec::new();
        let mut indices = BTreeMap::new();
        let mut triangles = Vec::new();
        let mut edges = BTreeMap::new();
        for &cell in &occupied {
            for axis in 0..3 {
                for positive in [false, true] {
                    let mut other = cell;
                    other[axis] = if positive {
                        cell[axis] + 1
                    } else {
                        cell[axis].wrapping_sub(1)
                    };
                    if occupied.contains(&other) {
                        continue;
                    }
                    if triangles.len() + 2 > budget {
                        return Err(reject());
                    }
                    let mut quad = [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[i, j]| {
                        let mut key = cell;
                        key[axis] += usize::from(positive);
                        key[(axis + 1) % 3] += i;
                        key[(axis + 2) % 3] += j;
                        *indices.entry(key).or_insert_with(|| {
                            vertices.push(coordinate(key));
                            vertices.len() - 1
                        })
                    });
                    if !positive {
                        quad.reverse()
                    }
                    for i in 0..4 {
                        let a = quad[i];
                        let b = quad[(i + 1) % 4];
                        let pair = edges.entry((a.min(b), a.max(b))).or_insert([false; 2]);
                        if std::mem::replace(&mut pair[usize::from(a < b)], true) {
                            return Err(reject());
                        }
                    }
                    let [a, b, c, d] = quad;
                    triangles.extend([[a, b, c], [a, c, d]]);
                }
            }
        }
        if triangles.is_empty()
            || edges.values().any(|&s| s != [true; 2])
            || vertices.len() > WORK_LIMIT / source.points_m.len()
        {
            return Err(reject());
        }
        let deviation = source.deviation_bound_m
            + distance_bound(&vertices, &triangles, &source.points_m).max(distance_bound(
                &source.points_m,
                &source.triangles,
                &vertices,
            ));
        if !deviation.is_finite() || deviation > limit_m {
            return Err(SolveError::InvalidMesh(format!(
                "The exterior wrap needs a deviation allowance of {deviation} m above the specified {limit_m} m"
            )));
        }
        Ok(SurfaceWrap {
            points_m: vertices,
            triangles,
            deviation_bound_m: deviation,
            ..source
        })
    }
}
