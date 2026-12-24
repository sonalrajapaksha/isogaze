use crate::{
    CaseError, RegionName, SolveError,
    case::read_document,
    faces::SurfaceMeasure,
    geometry::Vector,
    mesh_budget::invalid,
    solid_cylinder::SolidCylinder,
    solid::Elements,
    solid_mesh::{SolidMesh, SolidSurface, side_nodes},
};
use isogaze_core::project::sha256_bytes;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

const MESH_VERSION: u32 = 1;
const LARGEST_NODES: u64 = 2_000_000;
pub(crate) const HEXAHEDRON_LATTICE: [[usize; 3]; 20] = [
    [0, 0, 0],
    [2, 0, 0],
    [2, 2, 0],
    [0, 2, 0],
    [0, 0, 2],
    [2, 0, 2],
    [2, 2, 2],
    [0, 2, 2],
    [1, 0, 0],
    [2, 1, 0],
    [1, 2, 0],
    [0, 1, 0],
    [1, 0, 2],
    [2, 1, 2],
    [1, 2, 2],
    [0, 1, 2],
    [0, 0, 1],
    [2, 0, 1],
    [2, 2, 1],
    [0, 2, 1],
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuiltMesh {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<Block>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cylinder_sector: Option<CylinderSector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solid_cylinder: Option<SolidCylinder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipe_wedge: Option<PipeWedge>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub origin_m: [f64; 3],
    pub size_m: [f64; 3],
    pub divisions: [u32; 2],
    pub layers: Vec<Layer>,
    pub element: HexahedronOrder,
    pub faces: BTreeMap<BlockFace, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<BlockLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockLine {
    pub name: String,
    pub along: LineAxis,
    pub at: [f64; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineAxis {
    X,
    Y,
    Z,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CylinderSector {
    pub inner_radius_m: f64,
    pub outer_radius_m: f64,
    pub angle_deg: f64,
    pub length_m: f64,
    pub divisions: [u32; 2],
    pub layers: Vec<Layer>,
    pub element: HexahedronOrder,
    pub faces: BTreeMap<SectorFace, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub name: String,
    pub divisions: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HexahedronOrder {
    Hexahedron8,
    Hexahedron20,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockFace {
    XMin,
    XMax,
    YMin,
    YMax,
    ZMin,
    ZMax,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectorFace {
    Inner,
    Outer,
    StartAngle,
    EndAngle,
    Bottom,
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipeWedge {
    pub radius_m: f64,
    pub length_m: f64,
    pub axial_cells: u32,
    pub radial_cells: u32,
}

struct Lattice<'a> {
    divisions: [u32; 3],
    layers: &'a [Layer],
    element: HexahedronOrder,
    faces: Vec<(usize, bool, &'a str)>,
}

impl BuiltMesh {
    pub fn is_document(path: &Path) -> bool {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    }

    pub(crate) fn read_hashed(path: &Path) -> Result<(Self, String), SolveError> {
        let bytes = read_document(path)?;
        let label = path
            .file_name()
            .map_or_else(|| "mesh".into(), |name| name.to_string_lossy().into_owned());
        let mesh: Self =
            serde_json::from_slice(&bytes).map_err(|error| invalid(&label, error.to_string()))?;
        mesh.validate().map_err(|detail| invalid(&label, detail))?;
        Ok((mesh, sha256_bytes(&bytes)))
    }

    pub(crate) fn of_block(block: Block) -> Self {
        Self {
            version: MESH_VERSION,
            block: Some(block),
            cylinder_sector: None,
            solid_cylinder: None,
            pipe_wedge: None,
        }
    }

    pub(crate) fn of_pipe(pipe: PipeWedge) -> Self {
        Self {
            version: MESH_VERSION,
            block: None,
            cylinder_sector: None,
            solid_cylinder: None,
            pipe_wedge: Some(pipe),
        }
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != MESH_VERSION {
            return Err(format!("mesh version {} is not supported", self.version));
        }
        let positive = |values: &[f64]| {
            values
                .iter()
                .all(|value| value.is_finite() && (1e-9..=1e6).contains(value))
        };
        let shapes = (
            &self.block,
            &self.cylinder_sector,
            &self.solid_cylinder,
            &self.pipe_wedge,
        );
        let sound = match shapes {
            (Some(block), None, None, None) => {
                positive(&block.size_m) && block.origin_m.iter().all(|value| value.abs() <= 1e6)
            }
            (None, Some(sector), None, None) => {
                positive(&[
                    sector.inner_radius_m,
                    sector.outer_radius_m,
                    sector.length_m,
                ]) && sector.outer_radius_m > sector.inner_radius_m
                    && (1. ..=180.).contains(&sector.angle_deg)
            }
            (None, None, Some(cylinder), None) => positive(&[cylinder.radius_m, cylinder.length_m]),
            (None, None, None, Some(_)) => return Ok(()),
            _ => {
                return Err(
                    "a built mesh needs exactly one of block, cylinder_sector, solid_cylinder and pipe_wedge"
                        .into(),
                );
            }
        };
        if !sound {
            return Err("the size of the shape is outside the supported range".into());
        }
        let (nodes, is_divided) = if let Some(cylinder) = &self.solid_cylinder {
            (cylinder.node_bound(), cylinder.has_divisions())
        } else {
            let lattice = self.lattice().expect("a solid shape has a lattice");
            let corners: u64 = lattice
                .divisions
                .iter()
                .map(|&count| u64::from(count) + 1)
                .try_fold(1, u64::checked_mul)
                .unwrap_or(u64::MAX);
            let is_divided = !lattice.divisions.contains(&0)
                && lattice.layers.iter().all(|layer| layer.divisions > 0);
            (corners.saturating_mul(4), is_divided)
        };
        if !is_divided || nodes > LARGEST_NODES {
            return Err(format!(
                "the divisions must be at least 1 and give at most {LARGEST_NODES} nodes"
            ));
        }
        Ok(())
    }

    fn lattice(&self) -> Option<Lattice<'_>> {
        let lattice = |divisions: [u32; 2], layers, element, faces| Lattice {
            divisions: [
                divisions[0],
                divisions[1],
                <[Layer]>::iter(layers)
                    .map(|layer| layer.divisions)
                    .fold(0, u32::saturating_add),
            ],
            layers,
            element,
            faces,
        };
        if let Some(block) = &self.block {
            let faces = block
                .faces
                .iter()
                .map(|(face, name)| {
                    let (axis, high) = match face {
                        BlockFace::XMin => (0, false),
                        BlockFace::XMax => (0, true),
                        BlockFace::YMin => (1, false),
                        BlockFace::YMax => (1, true),
                        BlockFace::ZMin => (2, false),
                        BlockFace::ZMax => (2, true),
                    };
                    (axis, high, name.as_str())
                })
                .collect();
            return Some(lattice(
                block.divisions,
                &block.layers,
                block.element,
                faces,
            ));
        }
        self.cylinder_sector.as_ref().map(|sector| {
            let faces = sector
                .faces
                .iter()
                .map(|(face, name)| {
                    let (axis, high) = match face {
                        SectorFace::Inner => (0, false),
                        SectorFace::Outer => (0, true),
                        SectorFace::StartAngle => (1, false),
                        SectorFace::EndAngle => (1, true),
                        SectorFace::Bottom => (2, false),
                        SectorFace::Top => (2, true),
                    };
                    (axis, high, name.as_str())
                })
                .collect();
            lattice(sector.divisions, &sector.layers, sector.element, faces)
        })
    }

    fn position(&self, fraction: Vector) -> Vector {
        if let Some(block) = &self.block {
            return std::array::from_fn(|axis| {
                block.origin_m[axis] + block.size_m[axis] * fraction[axis]
            });
        }
        let sector = self
            .cylinder_sector
            .as_ref()
            .expect("a solid shape is a block or a cylinder sector");
        let radius =
            sector.inner_radius_m + (sector.outer_radius_m - sector.inner_radius_m) * fraction[0];
        let angle = sector.angle_deg.to_radians() * fraction[1];
        let on_axis = |value: f64| if value.abs() < 1e-15 { 0. } else { value };
        [
            radius * on_axis(angle.cos()),
            radius * on_axis(angle.sin()),
            sector.length_m * fraction[2],
        ]
    }

    pub(crate) fn solid(&self, sha256: String) -> Result<SolidMesh, CaseError> {
        if let Some(cylinder) = &self.solid_cylinder {
            return cylinder.solid(sha256);
        }
        let Some(lattice) = self.lattice() else {
            return Err(CaseError::MeshArgument(
                "a pipe wedge is a mesh for a flow, and the case needs a solid",
            ));
        };
        let [nx, ny, nz] = lattice.divisions.map(|count| 2 * count as usize);
        let is_quadratic = lattice.element == HexahedronOrder::Hexahedron20;
        let is_node = |at: [usize; 3]| {
            let odd = at.iter().filter(|index| *index % 2 == 1).count();
            odd == 0 || (is_quadratic && odd == 1)
        };
        let slot = |[i, j, k]: [usize; 3]| (i * (ny + 1) + j) * (nz + 1) + k;
        let mut number = vec![usize::MAX; (nx + 1) * (ny + 1) * (nz + 1)];
        let mut points = Vec::new();
        for i in 0..=nx {
            for j in 0..=ny {
                for k in 0..=nz {
                    if is_node([i, j, k]) {
                        number[slot([i, j, k])] = points.len();
                        points.push(self.position([
                            i as f64 / nx as f64,
                            j as f64 / ny as f64,
                            k as f64 / nz as f64,
                        ]));
                    }
                }
            }
        }
        let mut cells = Vec::new();
        let mut layer_of = Vec::new();
        for (index, layer) in lattice.layers.iter().enumerate() {
            layer_of.extend(std::iter::repeat_n(index, layer.divisions as usize));
        }
        let mut volumes: Vec<(RegionName, Vec<usize>)> = lattice
            .layers
            .iter()
            .map(|layer| Ok((RegionName::new("layers", &layer.name)?, Vec::new())))
            .collect::<Result<_, CaseError>>()?;
        let mut sides: Vec<Vec<(usize, usize)>> = vec![Vec::new(); lattice.faces.len()];
        for i in (0..nx).step_by(2) {
            for j in (0..ny).step_by(2) {
                for k in (0..nz).step_by(2) {
                    let cell = HEXAHEDRON_LATTICE.map(|[a, b, c]| [i + a, j + b, k + c]);
                    let element = cells.len();
                    cells.push(cell.map(|at| if is_node(at) { number[slot(at)] } else { 0 }));
                    volumes[layer_of[k / 2]].1.push(element);
                    for ((axis, high, _), members) in lattice.faces.iter().zip(&mut sides) {
                        let at = [i, j, k][*axis];
                        let end = [nx, ny, nz][*axis];
                        if (*high && at + 2 == end) || (!high && at == 0) {
                            let side = match (axis, high) {
                                (0, false) => 5,
                                (0, true) => 3,
                                (1, false) => 2,
                                (1, true) => 4,
                                (2, false) => 0,
                                _ => 1,
                            };
                            members.push((element, side));
                        }
                    }
                }
            }
        }
        let elements = if is_quadratic {
            Elements::QuadraticHexahedra(cells)
        } else {
            Elements::Hexahedra(
                cells
                    .into_iter()
                    .map(|cell| std::array::from_fn(|node| cell[node]))
                    .collect(),
            )
        };
        let surfaces = lattice
            .faces
            .iter()
            .zip(sides)
            .map(|((_, _, name), sides)| {
                let faces: Vec<_> = sides
                    .iter()
                    .map(|&(element, side)| side_nodes(&elements, element, side))
                    .collect();
                Ok(SolidSurface {
                    name: RegionName::new("faces", name)?,
                    measure: SurfaceMeasure::of(&points, &faces),
                    sides,
                })
            })
            .collect::<Result<_, CaseError>>()?;
        let mut surfaces: Vec<SolidSurface> = surfaces;
        for line in self.block.iter().flat_map(|block| &block.lines) {
            let (axis, others) = match line.along {
                LineAxis::X => (0, [1, 2]),
                LineAxis::Y => (1, [0, 2]),
                LineAxis::Z => (2, [0, 1]),
            };
            let steps = [nx, ny, nz];
            let mut at = [0; 3];
            for (other, fraction) in others.into_iter().zip(line.at) {
                let step = fraction * steps[other] as f64;
                if !(0. ..=1.).contains(&fraction) || (step - step.round()).abs() > 1e-6 {
                    return Err(CaseError::MeshLine {
                        line: line.name.clone(),
                    });
                }
                at[other] = step.round() as usize;
            }
            let mut nodes = Vec::new();
            for step in 0..=steps[axis] {
                at[axis] = step;
                if is_node(at) {
                    nodes.push(number[slot(at)]);
                }
            }
            let corners = steps[axis] / 2 + 1;
            if nodes.len() < corners || (nodes.len() != corners && nodes.len() != 2 * corners - 1) {
                return Err(CaseError::MeshLine {
                    line: line.name.clone(),
                });
            }
            surfaces.push(SolidSurface {
                name: RegionName::new("lines", &line.name)?,
                sides: Vec::new(),
                measure: SurfaceMeasure::of_line(&points, &nodes, nodes.len() != corners),
            });
        }
        Ok(SolidMesh {
            points,
            elements,
            volumes,
            surfaces,
            sha256,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beam_with_line(at: [f64; 2]) -> Result<SolidMesh, CaseError> {
        BuiltMesh::of_block(Block {
            origin_m: [0.; 3],
            size_m: [1., 0.2, 0.1],
            divisions: [4, 2],
            layers: vec![Layer {
                name: "beam".into(),
                divisions: 2,
            }],
            element: HexahedronOrder::Hexahedron20,
            faces: BTreeMap::new(),
            lines: vec![BlockLine {
                name: "middle".into(),
                along: LineAxis::Y,
                at,
            }],
        })
        .solid(String::new())
    }

    #[test]
    fn a_line_spreads_a_force_over_its_nodes_and_must_follow_the_mesh() {
        let mesh = beam_with_line([0.5, 0.5]).unwrap();
        let line = &mesh.surfaces[0].measure;
        let shares: Vec<f64> = line.node_share.values().copied().collect();
        let exact = [1. / 12., 4. / 12., 2. / 12., 4. / 12., 1. / 12.];
        assert_eq!(shares.len(), exact.len());
        for (found, exact) in shares.iter().zip(exact) {
            assert!((found - exact).abs() < 1e-12);
        }
        for (found, exact) in line.centroid.iter().zip([0.5, 0.1, 0.05]) {
            assert!((found - exact).abs() < 1e-12);
        }
        assert!(matches!(
            beam_with_line([0.51, 0.5]),
            Err(CaseError::MeshLine { .. })
        ));
        assert!(matches!(
            beam_with_line([0.125, 0.25]),
            Err(CaseError::MeshLine { .. })
        ));
    }
}
