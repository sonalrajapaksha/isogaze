use super::{BodyKind, GeometryDocument, Surface};
use crate::{
    BoundarySelection, BoundarySelector, MeshRequest, SolveError, Solver, VolumeSelection,
    VolumeSelector,
};
use serde::Serialize;
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Debug, Serialize)]
pub struct SizePlan {
    pub maximum_size_m: f64,
    pub estimated_cells: u64,
    pub edges_per_turn: u32,
    pub bodies: Vec<SolidSizing>,
}

#[derive(Debug, Serialize)]
pub struct SolidSizing {
    pub body: super::BodyId,
    pub target_m: f64,
    pub size_m: f64,
    pub estimated_cells: u64,
    pub curved_faces: Vec<FaceSizing>,
}

#[derive(Debug, Serialize)]
pub struct FaceSizing {
    pub face: super::FaceId,
    pub target_m: f64,
    pub size_m: f64,
    pub area_m2: f64,
}

impl SolidSizing {
    fn cost(&self, volume: f64) -> f64 {
        let base = volume / self.size_m.powi(3);
        let skin = self
            .curved_faces
            .iter()
            .map(|face| face.area_m2 * (face.size_m.powi(-2) - self.size_m.powi(-2)).max(0.))
            .sum::<f64>();
        (6. * 2f64.sqrt() * (base + skin)).ceil().max(1.)
    }

    fn relax(&mut self, floor: f64) {
        self.size_m = self.target_m.max(floor);
        for face in &mut self.curved_faces {
            face.size_m = face.target_m.max(floor);
        }
    }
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
        if self.bodies.len() as u64 > budget {
            return Err(SolveError::InvalidMesh(
                "At least one cell per solid is required".into(),
            ));
        }
        let mut plans = BTreeMap::new();
        for body in &self.bodies {
            let v = body.volume_m3.ok_or_else(invalid)?;
            let diagonal = crate::geometry::norm(crate::geometry::subtract(
                body.bounds.maximum_m,
                body.bounds.minimum_m,
            ));
            if body.kind != BodyKind::Solid
                || !v.is_finite()
                || v <= 0.
                || !body.area_m2.is_finite()
                || body.area_m2 <= 0.
                || !diagonal.is_finite()
                || diagonal <= 0.
            {
                return Err(invalid());
            }
            let wanted = size.min(diagonal / 8.).min(2. * v / body.area_m2);
            if !wanted.is_finite() || wanted <= 0. {
                return Err(invalid());
            }
            plans.insert(
                body.id.clone(),
                (
                    v,
                    SolidSizing {
                        body: body.id.clone(),
                        target_m: wanted,
                        size_m: wanted,
                        estimated_cells: 0,
                        curved_faces: vec![],
                    },
                ),
            );
        }
        for face in &self.faces {
            let radius = match face.surface {
                Surface::Cylinder { radius_m, .. } | Surface::Sphere { radius_m, .. } => radius_m,
                Surface::Torus { minor_radius_m, .. } => minor_radius_m,
                _ => continue,
            };
            if !radius.is_finite()
                || radius <= 0.
                || !face.area_m2.is_finite()
                || face.area_m2 <= 0.
            {
                return Err(invalid());
            }
            let (_, body) = plans.get_mut(&face.body).ok_or_else(invalid)?;
            let target_m = radius * std::f64::consts::TAU / 24.;
            if target_m < body.target_m {
                body.curved_faces.push(FaceSizing {
                    face: face.id.clone(),
                    target_m,
                    size_m: target_m,
                    area_m2: face.area_m2,
                });
            }
        }
        let mut total = |floor: f64| {
            let mut count = 0u64;
            for (v, plan) in plans.values_mut() {
                plan.relax(floor);
                plan.estimated_cells = plan.cost(*v) as u64;
                count = count.saturating_add(plan.estimated_cells);
            }
            count
        };
        let mut estimated_cells = total(0.);
        if estimated_cells > budget {
            let mut high = self
                .bodies
                .iter()
                .map(|b| {
                    crate::geometry::norm(crate::geometry::subtract(
                        b.bounds.maximum_m,
                        b.bounds.minimum_m,
                    ))
                })
                .fold(0., f64::max)
                * 4.;
            if total(high) > budget {
                return Err(invalid());
            }
            let mut low = 0.;
            for _ in 0..48 {
                let trial = (low + high) / 2.;
                if total(trial) > budget {
                    low = trial
                } else {
                    high = trial
                }
            }
            estimated_cells = total(high);
        }
        let bodies: Vec<_> = plans.into_values().map(|(_, plan)| plan).collect();
        Ok(SizePlan {
            maximum_size_m: bodies.iter().map(|part| part.size_m).fold(0., f64::max),
            edges_per_turn: 24,
            estimated_cells,
            bodies,
        })
    }

    pub fn tetra_request(
        &self,
        source: PathBuf,
        plan: &SizePlan,
    ) -> Result<MeshRequest, SolveError> {
        if self.bodies.is_empty()
            || self.bodies.iter().any(|body| body.kind != BodyKind::Solid)
            || self.not_read.iter().any(|item| {
                matches!(
                    item.entity.as_str(),
                    "manifold_solid_brep"
                        | "tessellated_solid"
                        | "tessellated_shell"
                        | "triangulated_face"
                )
            })
        {
            return Err(SolveError::InvalidMesh(
                "A tetrahedral request needs complete closed solids".into(),
            ));
        }
        let tolerance = self
            .bodies
            .iter()
            .map(|body| body.tolerance_m)
            .fold(1e-9, f64::max);
        let volumes = self
            .bodies
            .iter()
            .map(|body| VolumeSelection {
                name: body.id.0.clone(),
                select: if self.bodies.len() == 1 {
                    VolumeSelector::Remaining {}
                } else {
                    VolumeSelector::Box {
                        minimum_m: body.bounds.minimum_m,
                        maximum_m: body.bounds.maximum_m,
                    }
                },
            })
            .collect();
        let boundaries = self
            .faces
            .iter()
            .map(|face| BoundarySelection {
                name: face.id.0.clone(),
                select: BoundarySelector::CadFace {
                    area_m2: face.area_m2,
                    centre_m: face.centre_m,
                },
            })
            .collect();
        let mut region_sizes_m = BTreeMap::new();
        for body in &plan.bodies {
            if body.size_m < plan.maximum_size_m
                || body.size_m > body.target_m
                || !body.curved_faces.is_empty()
            {
                region_sizes_m.insert(body.body.0.clone(), body.size_m);
            }
            for face in &body.curved_faces {
                if face.size_m < body.size_m {
                    region_sizes_m.insert(face.face.0.clone(), face.size_m);
                }
            }
        }
        Ok(MeshRequest {
            region_sizes_m,
            refined_places: Vec::new(),
            version: 1,
            geometry: source,
            solver: Solver::Calculix,
            maximum_size_m: plan.maximum_size_m,
            selection_tolerance_m: tolerance,
            boundaries,
            volumes,
            sweep: None,
            edges_per_turn: Some(plan.edges_per_turn),
            joins_bodies: false,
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
        if result.provenance.geometry_sha256 != document.source.shape_sha256 {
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
        let volume = size_m.iter().product::<f64>();
        let area = 2. * (size_m[0] * size_m[1] + size_m[1] * size_m[2] + size_m[2] * size_m[0]);
        if !body.tolerance_m.is_finite()
            || body.tolerance_m < 0.
            || body.volume_m3.is_none_or(|v| {
                !v.is_finite() || (v - volume).abs() > area * body.tolerance_m + volume * 1e-12
            })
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
                    let area_m2 = volume / size_m[axis];
                    if !face.area_m2.is_finite()
                        || (face.area_m2 - area_m2).abs()
                            > 4. * body.tolerance_m * size_m.iter().copied().fold(0., f64::max)
                                + area_m2 * 1e-12
                    {
                        return Err(unsupported());
                    }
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
            grading: None,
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
        request.region_sizes_m.clear();
        request.sweep = Some(crate::Sweep {
            from: block.faces[&start].clone(),
            to: block.faces[&end].clone(),
            layers: Some((block.size_m[axis] / plan.maximum_size_m).ceil() as u32),
        });
        Ok(request)
    }
}

#[derive(Debug, Serialize)]
pub enum Refinement {
    StopWithinTarget { relative_error: f64 },
    StopAtCorner { edge: super::EdgeId },
    Refine { relative_error: f64, plan: SizePlan },
}

impl GeometryDocument {
    pub fn refine_static(
        &self,
        previous: &SizePlan,
        steps: [&crate::StaticEvidence; 2],
        relative_target: f64,
        budget: u64,
    ) -> Result<Refinement, SolveError> {
        let [coarse, fine] = steps;
        let a = coarse.maximum_displacement_m;
        let b = fine.maximum_displacement_m;
        if !a.is_finite()
            || !b.is_finite()
            || a < 0.
            || b <= 0.
            || !relative_target.is_finite()
            || relative_target <= 0.
            || relative_target >= 1.
        {
            return Err(SolveError::InvalidMesh("Refinement needs two comparable displacement results and a fractional error target between zero and one".into()));
        }
        if let Some(peak) = &fine.stress_peak
            && let Some(edge) = peak.singular_corner(
                self,
                self.bodies
                    .iter()
                    .map(|b| b.tolerance_m)
                    .fold(1e-9, f64::max),
            )
        {
            return Ok(Refinement::StopAtCorner { edge });
        }
        let relative_error = (a - b).abs() / b;
        if relative_error <= relative_target {
            return Ok(Refinement::StopWithinTarget { relative_error });
        }
        let factor = (relative_target / relative_error).sqrt().clamp(0.5, 0.9);
        let plan = self.plan_size(previous.maximum_size_m * factor, &[], budget)?;
        Ok(Refinement::Refine {
            relative_error,
            plan,
        })
    }
}
#[cfg(test)]
mod tests {
    use crate::cad::*;

    fn rectangular_document() -> GeometryDocument {
        let mut doc = GeometryDocument {
            version: 1,
            source: GeometrySource {
                name: "plate.step".into(),
                sha256: "a".repeat(64),
                shape_sha256: "b".repeat(64),
                format: SourceFormat::Step,
                unit: LengthUnit::Metre,
                metres_per_unit: 1.,
                unit_stated: false,
                schema: None,
                kernel: "test".into(),
            },
            parts: vec![Part {
                id: PartId("part".into()),
                parent: None,
                name: "plate".into(),
                colour: None,
                placement: Placement {
                    rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                    translation_m: [0.; 3],
                },
            }],
            bodies: vec![Body {
                id: BodyId("plate".into()),
                part: PartId("part".into()),
                kind: BodyKind::Solid,
                volume_m3: Some(0.05),
                area_m2: 2.2,
                centre_m: [0.5, 0.5, 0.025],
                bounds: Bounds {
                    minimum_m: [0.; 3],
                    maximum_m: [1., 1., 0.05],
                },
                tolerance_m: 1e-8,
            }],
            faces: vec![],
            edges: vec![],
            tolerances: vec![],
            findings: vec![],
            changes: vec![],
            not_read: vec![],
        };
        for i in 0..6 {
            let mut bounds = doc.bodies[0].bounds;
            let axis = i / 2;
            let mut normal = [0.; 3];
            if i % 2 == 0 {
                bounds.maximum_m[axis] = 0.;
                normal[axis] = -1.;
            } else {
                bounds.minimum_m[axis] = bounds.maximum_m[axis];
                normal[axis] = 1.;
            }
            doc.faces.push(Face {
                id: FaceId(format!("face{i}")),
                body: BodyId("plate".into()),
                surface: Surface::Plane {},
                area_m2: if axis == 2 { 1. } else { 0.05 },
                centre_m: std::array::from_fn(|j| (bounds.minimum_m[j] + bounds.maximum_m[j]) / 2.),
                normal,
                bounds,
                colour: None,
                neighbours: vec![],
            });
        }
        doc
    }

    #[test]
    fn section_and_sheet_use_the_view_of_the_original_source() {
        let mut doc = rectangular_document();
        let sides = doc.faces[..4]
            .iter()
            .map(|f| f.id.clone())
            .collect::<Vec<_>>();
        for face in &mut doc.faces[4..] {
            face.neighbours = sides.clone();
        }
        let ends = [doc.faces[4].id.clone(), doc.faces[5].id.clone()];
        let mut view = GeometryView {
            version: 1,
            source_sha256: doc.source.sha256.clone(),
            deviation_m: 1e-5,
            faces: vec![FaceView {
                face: ends[0].clone(),
                points_m: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
                triangles: vec![[0, 2, 1], [0, 3, 2]],
            }],
            edges: vec![],
        };
        let sweep = |v: &GeometryView| doc.sweep_section(v, [&ends[0], &ends[1]], 2, 4);
        let sheet = |v: &GeometryView| doc.mid_surface(v, std::slice::from_ref(&ends), 2);
        assert!(sheet(&view).is_ok());
        assert!(sweep(&view).is_ok());
        view.source_sha256 = doc.source.shape_sha256.clone();
        assert!(sheet(&view).is_err());
        assert!(sweep(&view).is_err());
    }

    #[test]
    fn named_boundaries_are_independent_of_corner_face_ids() {
        let mut doc = rectangular_document();
        let mut peak = crate::StressPeak {
            point_m: [0., 0., 0.025],
            von_mises_pa: 10.,
            regions: vec!["support".into(), "load".into()],
            likely_cause: crate::PeakCause::SurfaceJunction,
            element_span_m: 0.01,
        };
        doc.edges.push(Edge {
            id: EdgeId("inner".into()),
            body: BodyId("plate".into()),
            curve: Curve::Line {
                direction: [0., 0., 1.],
            },
            length_m: 0.05,
            ends_m: Some([[0.; 3], [0., 0., 0.05]]),
            centre_m: peak.point_m,
            join: EdgeJoin::Concave,
            faces: vec![FaceId("face0".into()), FaceId("face2".into())],
        });
        assert_eq!(
            peak.singular_corner(&doc, 1e-8),
            Some(EdgeId("inner".into()))
        );
        peak.point_m[2] = 0.06;
        assert!(peak.singular_corner(&doc, 1e-8).is_none());
    }

    #[test]
    fn rectangular_document_preserves_faces_and_relaxes_sizes_to_budget() {
        let mut doc = rectangular_document();
        let plan = doc.plan_size(0.1, &[0.03], 1000000).unwrap();
        assert_eq!(plan.maximum_size_m, 0.01);
        let limited = doc.plan_size(0.1, &[0.03], 100).unwrap();
        assert!(limited.estimated_cells <= 100);
        assert!(limited.bodies[0].size_m > limited.bodies[0].target_m);
        assert!(doc.sweep_block(&plan, 49999).is_err());
        assert_eq!(
            doc.sweep_block(&plan, 50000).unwrap().block.unwrap().faces[&crate::BlockFace::ZMax],
            "face5"
        );
        let shell = doc.reduce_block(&plan, 10000).unwrap();
        assert!(shell.require_solver().is_err());
        assert!(matches!(shell,ReducedMesh::Shell{quads,..} if quads.len()==10000));
        let peak = crate::StressPeak {
            point_m: [0., 0., 0.025],
            von_mises_pa: 10.,
            regions: vec!["face0".into(), "face2".into()],
            likely_cause: crate::PeakCause::SurfaceJunction,
            element_span_m: 0.01,
        };
        doc.edges.push(Edge {
            id: EdgeId("inside".into()),
            body: BodyId("plate".into()),
            curve: Curve::Line {
                direction: [0., 0., 1.],
            },
            length_m: 0.05,
            ends_m: Some([[0.; 3], [0., 0., 0.05]]),
            centre_m: peak.point_m,
            join: EdgeJoin::Convex,
            faces: vec![FaceId("face0".into()), FaceId("face2".into())],
        });
        assert!(peak.singular_corner(&doc, 1e-8).is_none());
        doc.edges[0].join = EdgeJoin::Concave;
        assert_eq!(
            peak.singular_corner(&doc, 1e-8),
            Some(EdgeId("inside".into()))
        );
        let mut bent = doc.clone();
        let inner = 0.098;
        let outer = 0.1;
        let make_skin = |radius: f64, hollow| Surface::Cylinder {
            axis: [0., 0., 1.],
            origin_m: [0.; 3],
            radius_m: radius,
            hollow,
        };
        bent.faces[0].surface = make_skin(outer, false);
        bent.faces[1].surface = make_skin(inner, true);
        for (i, radius) in [outer, inner].into_iter().enumerate() {
            bent.faces[i].area_m2 = radius * std::f64::consts::FRAC_PI_2 * 0.1;
        }
        let view = GeometryView {
            version: 1,
            source_sha256: bent.source.sha256.clone(),
            deviation_m: 1e-5,
            faces: vec![FaceView {
                face: bent.faces[0].id.clone(),
                points_m: vec![
                    [outer, 0., 0.],
                    [0., outer, 0.],
                    [0., outer, 0.1],
                    [outer, 0., 0.1],
                ],
                triangles: vec![[0, 1, 2], [0, 2, 3]],
            }],
            edges: vec![],
        };
        let skins = [[bent.faces[0].id.clone(), bent.faces[1].id.clone()]];
        let midsurface = bent.mid_surface(&view, &skins, 2).unwrap();
        assert!(midsurface.require_solver().is_err());
        let ReducedMesh::Sheet {
            points_m,
            thickness_m,
            ..
        } = midsurface
        else {
            panic!()
        };
        assert!((thickness_m - 0.002).abs() < 1e-12);
        assert!(
            points_m
                .iter()
                .all(|point| (point[0].hypot(point[1]) - 0.099).abs() < 1e-12)
        );
        assert!(bent.mid_surface(&view, &skins, 1).is_err());
        let mut curved = doc.clone();
        curved.faces[0].surface = Surface::Cylinder {
            axis: [0., 0., 1.],
            origin_m: [0.; 3],
            radius_m: 0.001,
            hollow: true,
        };
        curved.faces[0].area_m2 = 1e-5;
        let local = curved.plan_size(0.1, &[0.03], 1000000).unwrap();
        assert_eq!(local.maximum_size_m, plan.maximum_size_m);
        assert!(local.estimated_cells > plan.estimated_cells);
        let mut assembly = doc.clone();
        let mut other = doc.bodies[0].clone();
        other.id = BodyId("other".into());
        other.bounds.minimum_m[0] += 2.;
        other.bounds.maximum_m[0] += 2.;
        assembly.bodies.push(other);
        for mut face in doc.faces.clone() {
            face.id.0.push_str("_other");
            face.body = BodyId("other".into());
            face.bounds.minimum_m[0] += 2.;
            face.bounds.maximum_m[0] += 2.;
            assembly.faces.push(face);
        }
        assembly.bodies[1].volume_m3 = Some(0.005);
        let separate = assembly.plan_size(0.1, &[], 2_000_000).unwrap();
        assert!(separate.bodies[0].size_m < separate.bodies[1].size_m);
        let fitted = assembly.plan_size(0.1, &[], 500).unwrap();
        assert!(fitted.estimated_cells <= 500);
        assert!(fitted.bodies[1].size_m > fitted.bodies[1].target_m);
        let request = assembly
            .tetra_request("assembly.step".into(), &separate)
            .unwrap();
        assert_eq!(request.volumes.len(), 2);
        assert_eq!(request.volumes[1].name, "other");
        assert_eq!(request.boundaries.len(), 12);
        doc.faces.pop();
        assert!(doc.sweep_block(&plan, 50000).is_err());
    }
}
