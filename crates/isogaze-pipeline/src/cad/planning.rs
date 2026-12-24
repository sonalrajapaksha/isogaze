use super::{BodyKind, GeometryDocument, Surface};
use crate::{
    BoundarySelection, BoundarySelector, MeshRequest, SolveError, Solver, VolumeSelection,
    VolumeSelector,
};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Serialize)]
pub struct SizePlan {
    pub maximum_size_m: f64,
    pub estimated_cells: u64,
    pub edges_per_turn: u32,
}

impl GeometryDocument {
    pub fn plan_size(
        &self,
        target_m: f64,
        contact_sizes_m: &[f64],
        budget: u64,
    ) -> Result<SizePlan, SolveError> {
        let invalid = || {
            SolveError::InvalidMesh(
                "Provide a positive target size, contact sizes and measurable closed solids".into(),
            )
        };
        if !target_m.is_finite() || target_m <= 0. || self.bodies.is_empty() {
            return Err(invalid());
        }
        let mut size = target_m;
        for &contact in contact_sizes_m {
            if !contact.is_finite() || contact <= 0. {
                return Err(invalid());
            }
            size = size.min(contact / 3.);
        }
        let mut volume = 0.;
        for body in &self.bodies {
            if body.kind != BodyKind::Solid {
                return Err(invalid());
            }
            let v = body.volume_m3.ok_or_else(invalid)?;
            if !v.is_finite() || v <= 0. || !body.area_m2.is_finite() || body.area_m2 <= 0. {
                return Err(invalid());
            }
            volume += v;
            size = size.min(2. * v / body.area_m2 / 3.);
        }
        for face in &self.faces {
            let radius = match face.surface {
                Surface::Cylinder { radius_m, .. } | Surface::Sphere { radius_m, .. } => radius_m,
                Surface::Torus { minor_radius_m, .. } => minor_radius_m,
                _ => continue,
            };
            size = size.min(radius * std::f64::consts::TAU / 24.);
        }
        let count = (volume * 6. * 2f64.sqrt() / size.powi(3)).ceil();
        if !count.is_finite() || count < 1. || count > budget as f64 {
            return Err(SolveError::InvalidMesh(format!(
                "Estimated {count} tetrahedra exceed the available {budget} cells or the geometry has invalid dimensions"
            )));
        }
        Ok(SizePlan {
            maximum_size_m: size,
            estimated_cells: count as u64,
            edges_per_turn: 24,
        })
    }

    pub fn tetra_request(
        &self,
        source: PathBuf,
        plan: &SizePlan,
    ) -> Result<MeshRequest, SolveError> {
        let [body] = self.bodies.as_slice() else {
            return Err(SolveError::Unsupported(
                "Select one closed body for tetrahedral meshing".into(),
            ));
        };
        if body.kind != BodyKind::Solid || !self.not_read.is_empty() {
            return Err(SolveError::InvalidMesh(
                "Incomplete or open geometry cannot define a solid".into(),
            ));
        }
        let boundaries = self
            .faces
            .iter()
            .map(|face| BoundarySelection {
                name: face.id.0.clone(),
                select: BoundarySelector::Box {
                    minimum_m: face.bounds.minimum_m,
                    maximum_m: face.bounds.maximum_m,
                },
            })
            .collect();
        Ok(MeshRequest {
            version: 1,
            geometry: source,
            solver: Solver::Calculix,
            maximum_size_m: plan.maximum_size_m,
            selection_tolerance_m: body.tolerance_m.max(1e-9),
            boundaries,
            volumes: vec![VolumeSelection {
                name: body.id.0.clone(),
                select: VolumeSelector::Remaining {},
            }],
            sweep: None,
            edges_per_turn: Some(plan.edges_per_turn),
        })
    }
}

impl SizePlan {
    pub fn check_result(
        &self,
        document: &GeometryDocument,
        result: &crate::MeshResult,
        budget: u64,
    ) -> Result<(), SolveError> {
        if result.provenance.geometry_sha256 != document.source.sha256 {
            return Err(SolveError::InvalidMesh(
                "Mesh and geometry have different source digests".into(),
            ));
        }
        let count = result.mesh.cells().len();
        if count as u64 > budget {
            return Err(SolveError::InvalidMesh(format!(
                "{count} actual cells exceed the {budget} cell budget"
            )));
        }
        Ok(())
    }
}

impl GeometryDocument {
    pub fn sweep_block(
        &self,
        plan: &SizePlan,
        budget: u64,
    ) -> Result<crate::BuiltMesh, SolveError> {
        use crate::{Block, BlockFace::*, BuiltMesh, HexahedronOrder, Layer};
        let unsupported = || {
            SolveError::Unsupported("A block sweep requires one complete rectangular solid with six distinct axis-aligned planar faces".into())
        };
        let [body] = self.bodies.as_slice() else {
            return Err(unsupported());
        };
        if self.faces.len() != 6 || body.kind != BodyKind::Solid || !self.not_read.is_empty() {
            return Err(unsupported());
        }
        let origin_m = body.bounds.minimum_m;
        let size_m: [f64; 3] =
            std::array::from_fn(|axis| body.bounds.maximum_m[axis] - origin_m[axis]);
        if size_m
            .iter()
            .any(|&s| !s.is_finite() || s <= 2. * body.tolerance_m)
            || !plan.maximum_size_m.is_finite()
            || plan.maximum_size_m <= 0.
        {
            return Err(unsupported());
        }
        let mut faces = std::collections::BTreeMap::new();
        for face in &self.faces {
            if !matches!(face.surface, Surface::Plane {}) || face.body != body.id {
                return Err(unsupported());
            }
            let mut min = origin_m;
            let mut max = body.bounds.maximum_m;
            let mut found = None;
            for (i, side) in [XMin, XMax, YMin, YMax, ZMin, ZMax].into_iter().enumerate() {
                let axis = i / 2;
                let at = if i % 2 == 0 {
                    origin_m[axis]
                } else {
                    body.bounds.maximum_m[axis]
                };
                min[axis] = at;
                max[axis] = at;
                if (0..3).all(|j| {
                    (face.bounds.minimum_m[j] - min[j]).abs() <= body.tolerance_m
                        && (face.bounds.maximum_m[j] - max[j]).abs() <= body.tolerance_m
                }) {
                    found = Some(side);
                }
                min[axis] = origin_m[axis];
                max[axis] = body.bounds.maximum_m[axis];
            }
            if faces
                .insert(found.ok_or_else(unsupported)?, face.id.0.clone())
                .is_some()
            {
                return Err(unsupported());
            }
        }
        let [x, y, z] = size_m.map(|s| (s / plan.maximum_size_m).ceil());
        if x * y * z > budget as f64 || x.max(y).max(z) > u32::MAX as f64 {
            return Err(SolveError::InvalidMesh(format!(
                "Block sweep needs {} cells, budget {budget}",
                x * y * z
            )));
        }
        let mesh = BuiltMesh::of_block(Block {
            origin_m,
            size_m,
            divisions: [x as u32, y as u32],
            layers: vec![Layer {
                name: body.id.0.clone(),
                divisions: z as u32,
            }],
            element: HexahedronOrder::Hexahedron20,
            faces,
            lines: vec![],
        });
        mesh.validate().map_err(SolveError::InvalidMesh)?;
        Ok(mesh)
    }
}

impl GeometryDocument {
    pub fn flow_sweep(
        &self,
        source: PathBuf,
        plan: &SizePlan,
        axis: usize,
        budget: u64,
    ) -> Result<MeshRequest, SolveError> {
        use crate::BlockFace::*;
        let &(start, end) = [(XMin, XMax), (YMin, YMax), (ZMin, ZMax)]
            .get(axis)
            .ok_or_else(|| SolveError::InvalidMesh("Sweep axis must be 0, 1 or 2".into()))?;
        let block = self
            .sweep_block(plan, budget)?
            .block
            .ok_or_else(|| SolveError::InvalidMesh("Missing sweep block".into()))?;
        let mut request = self.tetra_request(source, plan)?;
        request.solver = Solver::OpenFoam;
        request.sweep = Some(crate::Sweep {
            from: block.faces[&start].clone(),
            to: block.faces[&end].clone(),
            layers: Some((block.size_m[axis] / plan.maximum_size_m).ceil() as u32),
        });
        Ok(request)
    }
}
