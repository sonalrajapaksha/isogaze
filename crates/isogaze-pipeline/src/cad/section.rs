use super::{FaceId, FaceView, GeometryDocument, GeometryView, Surface};
use crate::{
    BoundaryRegion, CellFace, Element, MeshParts, SolveError, VolumeMesh, VolumeRegion,
    geometry::{add, cross, dot, norm, scale, subtract, unit},
};
use std::collections::BTreeMap;

impl FaceView {
    pub fn extrude_section(
        &self,
        offset_m: [f64; 3],
        layers: u32,
        budget: u64,
        names: [String; 4],
    ) -> Result<VolumeMesh, SolveError> {
        let reject = || {
            SolveError::InvalidMesh("A straight sweep needs one connected planar section, positive normal travel, valid triangles and enough cells".into())
        };
        let count = self
            .triangles
            .len()
            .checked_mul(layers as usize)
            .ok_or_else(reject)?;
        let nodes = self
            .points_m
            .len()
            .checked_mul(layers as usize + 1)
            .ok_or_else(reject)?;
        if count == 0
            || count as u64 > budget
            || count as u64 > crate::mesh_budget::ENTRIES / 6
            || nodes > u32::MAX as usize
            || nodes > count.saturating_mul(6)
        {
            return Err(reject());
        }
        if offset_m.iter().any(|x| !x.is_finite()) {
            return Err(reject());
        }
        let direction = unit(offset_m).ok_or_else(reject)?;
        let start = *self.points_m.first().ok_or_else(reject)?;
        if self.points_m.iter().any(|p| {
            dot(subtract(*p, start), direction).abs() > 1e-9 || p.iter().any(|v| !v.is_finite())
        }) {
            return Err(reject());
        }
        let [first, last, wall, body] = names;
        let mut patches = [first, last, wall].map(|name| BoundaryRegion {
            name,
            faces: vec![],
        });
        let mut indices = Vec::with_capacity(count * 6);
        let mut edges = BTreeMap::new();
        let width = self.points_m.len() as u32;
        for (index, &[a, b, c]) in self.triangles.iter().enumerate() {
            if a >= width || b >= width || c >= width {
                return Err(reject());
            }
            let [p, q, r] = [a, b, c].map(|i| self.points_m[i as usize]);
            let signed = dot(cross(subtract(q, p), subtract(r, p)), direction);
            if !signed.is_finite() || signed == 0. {
                return Err(reject());
            }
            let corners = if signed < 0. { [a, b, c] } else { [a, c, b] };
            let base = index as u32 * layers;
            patches[0].faces.push(CellFace(base, 0));
            patches[1].faces.push(CellFace(base + layers - 1, 1));
            for k in 0..layers {
                indices.extend(corners.map(|i| i + width * k));
                indices.extend(corners.map(|i| i + width * (k + 1)));
            }
            for side in 0..3 {
                let x = corners[side];
                let y = corners[(side + 1) % 3];
                let pair = edges.entry((x.min(y), x.max(y))).or_insert([None; 2]);
                if pair[usize::from(x < y)]
                    .replace((base, side as u8 + 2))
                    .is_some()
                {
                    return Err(reject());
                }
            }
        }
        for sides in edges.values() {
            if let [Some((base, side)), None] | [None, Some((base, side))] = *sides {
                patches[2]
                    .faces
                    .extend((0..layers).map(|layer| CellFace(base + layer, side)));
            }
        }
        let mut points = Vec::with_capacity(nodes);
        for layer in 0..=layers {
            let delta = scale(offset_m, f64::from(layer) / f64::from(layers));
            points.extend(self.points_m.iter().map(|&p| add(p, delta)));
        }
        MeshParts {
            element: Element::Wedge6,
            points,
            connectivity: indices,
            boundaries: patches.into(),
            volumes: vec![VolumeRegion {
                name: body,
                cells: (0..count as u32).collect(),
            }],
        }
        .try_into()
    }
}

impl GeometryDocument {
    pub fn sweep_section(
        &self,
        view: &GeometryView,
        ends: [&FaceId; 2],
        layers: u32,
        budget: u64,
    ) -> Result<VolumeMesh, SolveError> {
        let reject = || {
            SolveError::Unsupported("A sweep needs matching planar end profiles, the same source shape, straight side walls and one constant section".into())
        };
        let [body] = self.bodies.as_slice() else {
            return Err(reject());
        };
        let [a, b] = ends.map(|id| self.face(id));
        let (Some(a), Some(b)) = (a, b) else {
            return Err(reject());
        };
        let delta = subtract(b.centre_m, a.centre_m);
        let axis = unit(delta).ok_or_else(reject)?;
        let tolerance = body.tolerance_m.max(1e-9);
        if self.source.shape_sha256 != view.source_sha256
            || !self.not_read.is_empty()
            || !matches!(a.surface, Surface::Plane {})
            || !matches!(b.surface, Surface::Plane {})
            || dot(a.normal, axis) > -0.999999
            || dot(b.normal, axis) < 0.999999
            || (a.area_m2 - b.area_m2).abs() > a.area_m2 * 1e-6
            || body
                .volume_m3
                .is_none_or(|v| (v - a.area_m2 * norm(delta)).abs() > v * 1e-6)
        {
            return Err(reject());
        }
        if a.neighbours.len() != b.neighbours.len()
            || !a.neighbours.iter().all(|id| b.neighbours.contains(id))
        {
            return Err(reject());
        }
        for face in &self.faces {
            if face.id == a.id || face.id == b.id {
                continue;
            }
            match face.surface {
                Surface::Plane {} if dot(face.normal, axis).abs() < 1e-7 => {}
                Surface::Cylinder { axis: along, .. } if dot(along, axis).abs() > 0.999999 => {}
                _ => return Err(reject()),
            }
            if !a.neighbours.contains(&face.id) {
                return Err(reject());
            }
        }
        let cap = view
            .faces
            .iter()
            .find(|part| part.face == a.id)
            .ok_or_else(reject)?;
        if cap
            .points_m
            .iter()
            .any(|&p| dot(subtract(p, a.centre_m), axis).abs() > tolerance)
        {
            return Err(reject());
        }
        cap.extrude_section(
            delta,
            layers,
            budget,
            [
                a.id.0.clone(),
                b.id.0.clone(),
                "walls".into(),
                body.id.0.clone(),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swept_ring_leaves_the_bore_open() {
        let section = FaceView {
            face: FaceId("end".into()),
            points_m: vec![
                [-2., -2., 0.],
                [2., -2., 0.],
                [2., 2., 0.],
                [-2., 2., 0.],
                [-1., -1., 0.],
                [1., -1., 0.],
                [1., 1., 0.],
                [-1., 1., 0.],
            ],
            triangles: vec![
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        };
        let sweep = |limit| {
            section.extrude_section(
                [0., 0., 3.],
                3,
                limit,
                ["start", "end", "skin", "body"].map(String::from),
            )
        };
        let mesh = sweep(24).unwrap();
        assert_eq!(mesh.cells().len(), 24);
        assert!(mesh.unassigned_faces().is_empty());
        assert_eq!(
            mesh.boundaries()
                .iter()
                .find(|r| r.name == "skin")
                .unwrap()
                .faces
                .len(),
            24
        );
        assert!(sweep(23).is_err());
    }
}
