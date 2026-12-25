use super::{FaceId, GeometryDocument, GeometryView, ReducedMesh, Surface};
use crate::{
    SolveError,
    geometry::{add, dot, norm, scale, subtract, unit},
};
use std::collections::{BTreeMap, BTreeSet};

impl GeometryDocument {
    pub fn mid_surface(
        &self,
        view: &GeometryView,
        pairs: &[[FaceId; 2]],
        budget: u64,
    ) -> Result<ReducedMesh, SolveError> {
        let unsupported = || {
            SolveError::Unsupported("A wall needs opposing planar or coaxial cylindrical skins, one common thickness and a connected midsurface".into())
        };
        if self.source.sha256 != view.source_sha256 || !self.not_read.is_empty() || pairs.is_empty()
        {
            return Err(unsupported());
        }
        let mut thickness = None;
        let mut names = BTreeSet::new();
        let mut points = Vec::new();
        let mut indices = BTreeMap::new();
        let mut triangles = Vec::new();
        let mut patches = Vec::new();
        let mut sides = BTreeMap::new();
        let mut body_id = None;
        let mut borders = BTreeMap::new();
        for [outer, inner] in pairs {
            let a = self.face(outer).ok_or_else(unsupported)?;
            let b = self.face(inner).ok_or_else(unsupported)?;
            let body = self.body(&a.body).ok_or_else(unsupported)?;
            if a.body != b.body
                || body_id.replace(&a.body).is_some_and(|id| id != &a.body)
                || !names.insert(outer)
                || !names.insert(inner)
            {
                return Err(unsupported());
            }
            let tol = body.tolerance_m.max(1e-9);
            let (width, curve) = match (&a.surface, &b.surface) {
                (Surface::Plane {}, Surface::Plane {}) if dot(a.normal, b.normal) < -0.999999 => {
                    let separation = subtract(a.centre_m, b.centre_m);
                    let gap = dot(separation, a.normal);
                    if norm(subtract(separation, scale(a.normal, gap))) > tol
                        || (a.area_m2 - b.area_m2).abs() > 1e-6 * a.area_m2
                    {
                        return Err(unsupported());
                    }
                    (gap, None)
                }
                (
                    Surface::Cylinder {
                        axis,
                        origin_m,
                        radius_m,
                        hollow: false,
                    },
                    Surface::Cylinder {
                        axis: second,
                        origin_m: other,
                        radius_m: r,
                        hollow: true,
                    },
                ) => {
                    let offset = subtract(*origin_m, *other);
                    if dot(*axis, *second).abs() < 0.999999
                        || norm(subtract(offset, scale(*axis, dot(offset, *axis)))) > tol
                        || (a.area_m2 / radius_m - b.area_m2 / r).abs()
                            > 1e-6 * a.area_m2 / radius_m
                    {
                        return Err(unsupported());
                    }
                    (radius_m - r, Some((*axis, *origin_m)))
                }
                _ => return Err(unsupported()),
            };
            if !width.is_finite()
                || width <= 2. * tol
                || thickness.is_some_and(|old: f64| (width - old).abs() > tol)
                || view.deviation_m > width / 4.
            {
                return Err(unsupported());
            }
            thickness = Some(width);
            let patch = view
                .faces
                .iter()
                .find(|face| &face.face == outer)
                .ok_or_else(unsupported)?;
            if patch.triangles.is_empty()
                || patch.triangles.len() as u64 > budget.saturating_sub(triangles.len() as u64)
                || triangles.len() + patch.triangles.len()
                    > crate::mesh_budget::ENTRIES as usize / 12
            {
                return Err(unsupported());
            }
            let middle_of = |p: [f64; 3]| {
                let normal = match curve {
                    Some((axis, centre)) => {
                        let offset = subtract(p, centre);
                        unit(subtract(offset, scale(axis, dot(offset, axis))))?
                    }
                    None => a.normal,
                };
                let middle = add(p, scale(normal, -width / 2.));
                let grid = middle.map(|v| (v / tol).round());
                (!grid.iter().any(|x| !x.is_finite() || x.abs() > 4.5e15))
                    .then(|| (middle, grid.map(|v| v as i64)))
            };
            for cell in &patch.triangles {
                let mut ids = [0; 3];
                for (local, &id) in cell.iter().enumerate() {
                    let p = *patch.points_m.get(id as usize).ok_or_else(unsupported)?;
                    let (middle, grid) = middle_of(p).ok_or_else(unsupported)?;
                    ids[local] = *indices.entry(grid).or_insert_with(|| {
                        points.push(middle);
                        points.len() - 1
                    });
                }
                let [i, j, k] = ids;
                let area = norm(crate::geometry::cross(
                    subtract(points[j], points[i]),
                    subtract(points[k], points[i]),
                ));
                if !area.is_finite() || area <= 0. {
                    return Err(unsupported());
                }
                for (x, y) in [(i, j), (j, k), (k, i)] {
                    let used = sides.entry((x.min(y), x.max(y))).or_insert([false; 2]);
                    if std::mem::replace(&mut used[usize::from(x < y)], true) {
                        return Err(unsupported());
                    }
                }
                triangles.push(ids);
                patches.push([outer.clone(), inner.clone()]);
            }
            for border in &view.edges {
                let beside = self
                    .edges
                    .iter()
                    .any(|edge| edge.id == border.edge && edge.faces.contains(outer));
                let nodes = border
                    .points_m
                    .iter()
                    .map(|&point| indices.get(&middle_of(point)?.1).copied())
                    .collect::<Option<Vec<_>>>();
                if beside && let Some(nodes) = nodes.filter(|nodes| nodes.len() > 1) {
                    borders.insert(border.edge.0.clone(), nodes);
                }
            }
        }
        let mut links = vec![vec![]; points.len()];
        for (i, j) in sides.into_keys() {
            links[i].push(j);
            links[j].push(i);
        }
        let mut seen = vec![false; points.len()];
        let mut pending = vec![0];
        while let Some(node) = pending.pop() {
            if !std::mem::replace(&mut seen[node], true) {
                pending.extend(&links[node])
            }
        }
        if seen.contains(&false) {
            return Err(unsupported());
        }
        Ok(ReducedMesh::Sheet {
            points_m: points,
            triangles,
            skins: patches,
            borders,
            thickness_m: thickness.ok_or_else(unsupported)?,
        })
    }
}
