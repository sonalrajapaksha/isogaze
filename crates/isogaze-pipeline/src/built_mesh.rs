use crate::{
    CaseError, RegionName, SolveError,
    case::read_document,
    faces::SurfaceMeasure,
    geometry::Vector,
    mesh_budget::invalid,
    mesh_parts::{self, MeshPart},
    solid::Elements,
    solid_cylinder::SolidCylinder,
    solid_mesh::{SolidMesh, SolidSurface, side_nodes},
};
use isogaze_core::project::sha256_bytes;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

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
    pub hollow_sphere: Option<HollowSphere>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipe_wedge: Option<PipeWedge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annulus: Option<Annulus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<MeshPart>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grading: Option<[f64; 3]>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grading: Option<[f64; 3]>,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HollowSphere {
    pub inner_radius_m: f64,
    pub outer_radius_m: f64,
    pub angular_divisions: u32,
    pub layers: Vec<Layer>,
    pub element: HexahedronOrder,
    pub faces: BTreeMap<SphereFace, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SphereFace {
    Inner,
    Outer,
    XSymmetry,
    YSymmetry,
    ZSymmetry,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipeWedge {
    pub radius_m: f64,
    pub length_m: f64,
    pub axial_cells: u32,
    pub radial_cells: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annulus {
    pub inner_radius_m: f64,
    pub outer_radius_m: f64,
    pub length_m: f64,
    pub divisions: [u32; 3],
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
            hollow_sphere: None,
            annulus: None,
            pipe_wedge: None,
            parts: Vec::new(),
        }
    }

    pub(crate) fn of_pipe(pipe: PipeWedge) -> Self {
        Self {
            version: MESH_VERSION,
            block: None,
            cylinder_sector: None,
            solid_cylinder: None,
            hollow_sphere: None,
            annulus: None,
            pipe_wedge: Some(pipe),
            parts: Vec::new(),
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.version != MESH_VERSION {
            return Err(format!("mesh version {} is not supported", self.version));
        }
        let positive = |values: &[f64]| {
            values
                .iter()
                .all(|value| value.is_finite() && (1e-9..=1e6).contains(value))
        };
        let count = usize::from(self.block.is_some())
            + usize::from(self.cylinder_sector.is_some())
            + usize::from(self.solid_cylinder.is_some())
            + usize::from(self.hollow_sphere.is_some())
            + usize::from(self.pipe_wedge.is_some())
            + usize::from(self.annulus.is_some())
            + usize::from(!self.parts.is_empty());
        if count != 1 {
            return Err(
                "a built mesh needs exactly one of block, cylinder_sector, solid_cylinder, hollow_sphere, pipe_wedge, annulus and parts"
                    .into(),
            );
        }
        if self.pipe_wedge.is_some() {
            return Ok(());
        }
        if !self.parts.is_empty() {
            return mesh_parts::validate(&self.parts);
        }
        if let Some(annulus) = &self.annulus {
            let [radial, angular, axial] = annulus.divisions.map(u64::from);
            if !positive(&[
                annulus.inner_radius_m,
                annulus.outer_radius_m,
                annulus.length_m,
            ]) || annulus.outer_radius_m <= annulus.inner_radius_m
                || angular < 8
                || radial == 0
                || axial == 0
                || radial.saturating_mul(angular).saturating_mul(axial) > 200_000
            {
                return Err("an annulus needs positive ordered radii, a positive length, at least eight angular divisions and no more than 200,000 cells".into());
            }
            return Ok(());
        }
        if let Some(sphere) = &self.hollow_sphere {
            if !positive(&[sphere.inner_radius_m, sphere.outer_radius_m])
                || sphere.outer_radius_m <= sphere.inner_radius_m
            {
                return Err("the size of the shape is outside the supported range".into());
            }
            let nr = sphere
                .layers
                .iter()
                .map(|layer| layer.divisions)
                .fold(0u32, u32::saturating_add);
            let n = u64::from(sphere.angular_divisions);
            let elements = 3u64
                .saturating_mul(n)
                .saturating_mul(n)
                .saturating_mul(u64::from(nr));
            if sphere.angular_divisions == 0
                || sphere.layers.is_empty()
                || sphere.layers.iter().any(|layer| layer.divisions == 0)
                || elements.saturating_mul(8) > LARGEST_NODES
            {
                return Err(format!(
                    "the divisions must be at least 1 and give at most {LARGEST_NODES} nodes"
                ));
            }
            return Ok(());
        }
        let sound = match (&self.block, &self.cylinder_sector, &self.solid_cylinder) {
            (Some(block), _, _) => {
                positive(&block.size_m) && block.origin_m.iter().all(|value| value.abs() <= 1e6)
            }
            (_, Some(sector), _) => {
                positive(&[
                    sector.inner_radius_m,
                    sector.outer_radius_m,
                    sector.length_m,
                ]) && sector.outer_radius_m > sector.inner_radius_m
                    && (1. ..=180.).contains(&sector.angle_deg)
            }
            (_, _, Some(cylinder)) => positive(&[cylinder.radius_m, cylinder.length_m]),
            _ => unreachable!(),
        };
        let sound = sound
            && self
                .grading()
                .is_none_or(|grading| grading.iter().all(|g| (1. ..=6.).contains(&g.abs())));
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

    fn grading(&self) -> Option<Vector> {
        let of_block = self.block.as_ref().and_then(|block| block.grading);
        of_block.or_else(|| self.cylinder_sector.as_ref()?.grading)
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
        if !self.parts.is_empty() {
            return mesh_parts::solid(&self.parts, sha256);
        }
        if let Some(cylinder) = &self.solid_cylinder {
            return cylinder.solid(sha256);
        }
        if let Some(sphere) = &self.hollow_sphere {
            return build_hollow_sphere(sphere, sha256);
        }
        let Some(lattice) = self.lattice() else {
            return Err(CaseError::MeshArgument(
                "this built mesh is for a flow and the case needs a solid",
            ));
        };
        let [nx, ny, nz] = lattice.divisions.map(|count| 2 * count as usize);
        let is_quadratic = lattice.element == HexahedronOrder::Hexahedron20;
        let is_node = |at: [usize; 3]| {
            let odd = at.iter().filter(|index| *index % 2 == 1).count();
            odd == 0 || (is_quadratic && odd == 1)
        };
        let slot = |[i, j, k]: [usize; 3]| (i * (ny + 1) + j) * (nz + 1) + k;
        let grading = self.grading();
        let mut number = vec![usize::MAX; (nx + 1) * (ny + 1) * (nz + 1)];
        let mut points = Vec::new();
        for i in 0..=nx {
            for j in 0..=ny {
                for k in 0..=nz {
                    if is_node([i, j, k]) {
                        number[slot([i, j, k])] = points.len();
                        points.push(self.position(match grading {
                            None => [
                                i as f64 / nx as f64,
                                j as f64 / ny as f64,
                                k as f64 / nz as f64,
                            ],
                            Some([x, y, z]) => [
                                mesh_parts::graded(i, nx, x),
                                mesh_parts::graded(j, ny, y),
                                mesh_parts::graded(k, nz, z),
                            ],
                        }));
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

struct PointTable {
    points: Vec<Vector>,
    index: HashMap<[i64; 3], usize>,
    scale: f64,
}

impl PointTable {
    fn new(scale: f64) -> Self {
        Self {
            points: Vec::new(),
            index: HashMap::new(),
            scale,
        }
    }

    fn insert(&mut self, point: Vector) -> usize {
        let inv = 1e9 / self.scale;
        let eps = 1e-15 * self.scale;
        let clean = point.map(|value| if value.abs() < eps { 0. } else { value });
        let key = clean.map(|value| (value * inv).round() as i64);
        if let Some(&id) = self.index.get(&key) {
            return id;
        }
        let id = self.points.len();
        self.points.push(clean);
        self.index.insert(key, id);
        id
    }
}

fn is_hex_node(at: [usize; 3], is_quadratic: bool) -> bool {
    let odd = at.iter().filter(|index| *index % 2 == 1).count();
    odd == 0 || (is_quadratic && odd == 1)
}

fn finalize_hex_mesh<F: Ord + Copy>(
    points: Vec<Vector>,
    cells: Vec<[usize; 20]>,
    volumes: Vec<(RegionName, Vec<usize>)>,
    face_names: &BTreeMap<F, String>,
    face_sides: BTreeMap<F, Vec<(usize, usize)>>,
    is_quadratic: bool,
    sha256: String,
) -> Result<SolidMesh, CaseError> {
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
    let surfaces = face_names
        .iter()
        .map(|(face, name)| {
            let sides = face_sides.get(face).cloned().unwrap_or_default();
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
    Ok(SolidMesh {
        points,
        elements,
        volumes,
        surfaces,
        sha256,
    })
}

fn build_hollow_sphere(sphere: &HollowSphere, sha256: String) -> Result<SolidMesh, CaseError> {
    let n = sphere.angular_divisions as usize;
    let nr: usize = sphere
        .layers
        .iter()
        .map(|layer| layer.divisions as usize)
        .sum();
    let is_quadratic = sphere.element == HexahedronOrder::Hexahedron20;
    let mut table = PointTable::new(sphere.outer_radius_m);
    let mut cells = Vec::new();
    let mut layer_of = Vec::with_capacity(nr);
    for (index, layer) in sphere.layers.iter().enumerate() {
        layer_of.extend(std::iter::repeat_n(index, layer.divisions as usize));
    }
    let mut volumes: Vec<(RegionName, Vec<usize>)> = sphere
        .layers
        .iter()
        .map(|layer| Ok((RegionName::new("layers", &layer.name)?, Vec::new())))
        .collect::<Result<_, CaseError>>()?;
    let mut face_sides: BTreeMap<SphereFace, Vec<(usize, usize)>> = BTreeMap::new();
    let n2 = 2 * n;
    let nr2 = 2 * nr;

    for patch in 0..3usize {
        let slot = |[i, j, k]: [usize; 3]| (i * (n2 + 1) + j) * (nr2 + 1) + k;
        let mut ids = vec![usize::MAX; (n2 + 1) * (n2 + 1) * (nr2 + 1)];
        for i in 0..=n2 {
            let u = i as f64 / n2 as f64;
            for j in 0..=n2 {
                let v = j as f64 / n2 as f64;
                let raw = match patch {
                    0 => [1., u, v],
                    1 => [v, 1., u],
                    _ => [u, v, 1.],
                };
                let norm = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
                let dir = raw.map(|value| value / norm);
                for k in 0..=nr2 {
                    if is_hex_node([i, j, k], is_quadratic) {
                        let r = sphere.inner_radius_m
                            + (sphere.outer_radius_m - sphere.inner_radius_m)
                                * (k as f64 / nr2 as f64);
                        ids[slot([i, j, k])] = table.insert(dir.map(|value| value * r));
                    }
                }
            }
        }
        let (i_face, j_face) = match patch {
            0 => (SphereFace::YSymmetry, SphereFace::ZSymmetry),
            1 => (SphereFace::ZSymmetry, SphereFace::XSymmetry),
            _ => (SphereFace::XSymmetry, SphereFace::YSymmetry),
        };
        for i in (0..n2).step_by(2) {
            for j in (0..n2).step_by(2) {
                for k in (0..nr2).step_by(2) {
                    let cell = HEXAHEDRON_LATTICE.map(|[a, b, c]| {
                        let at = [i + a, j + b, k + c];
                        if is_hex_node(at, is_quadratic) {
                            ids[slot(at)]
                        } else {
                            0
                        }
                    });
                    let element = cells.len();
                    cells.push(cell);
                    volumes[layer_of[k / 2]].1.push(element);
                    if k == 0 {
                        face_sides
                            .entry(SphereFace::Inner)
                            .or_default()
                            .push((element, 0));
                    }
                    if k + 2 == nr2 {
                        face_sides
                            .entry(SphereFace::Outer)
                            .or_default()
                            .push((element, 1));
                    }
                    if i == 0 {
                        face_sides.entry(i_face).or_default().push((element, 5));
                    }
                    if j == 0 {
                        face_sides.entry(j_face).or_default().push((element, 2));
                    }
                }
            }
        }
    }

    finalize_hex_mesh(
        table.points,
        cells,
        volumes,
        &sphere.faces,
        face_sides,
        is_quadratic,
        sha256,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calculix::mesh_quality;
    use std::f64::consts::PI;

    fn tet_volume(a: Vector, b: Vector, c: Vector, d: Vector) -> f64 {
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let ad = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        (cross[0] * ad[0] + cross[1] * ad[1] + cross[2] * ad[2]) / 6.
    }

    fn hex_volume(points: &[Vector], corners: [usize; 8]) -> f64 {
        let p = corners.map(|id| points[id]);
        tet_volume(p[0], p[1], p[3], p[4])
            + tet_volume(p[1], p[2], p[3], p[6])
            + tet_volume(p[1], p[4], p[5], p[6])
            + tet_volume(p[3], p[4], p[6], p[7])
            + tet_volume(p[1], p[3], p[4], p[6])
    }

    fn total_volume_and_min(mesh: &SolidMesh) -> (f64, f64) {
        let corners_list: Vec<[usize; 8]> = match &mesh.elements {
            Elements::Hexahedra(cells) => cells.clone(),
            Elements::QuadraticHexahedra(cells) => cells
                .iter()
                .map(|cell| std::array::from_fn(|idx| cell[idx]))
                .collect(),
            Elements::QuadraticTetrahedra(_) => unreachable!(),
        };
        let mut total = 0.;
        let mut min_vol = f64::INFINITY;
        for corners in corners_list {
            let vol = hex_volume(&mesh.points, corners);
            min_vol = min_vol.min(vol);
            total += vol;
        }
        (total, min_vol)
    }

    #[test]
    fn hollow_sphere_has_exact_octant_geometry_and_positive_elements() {
        let inner = 0.05;
        let outer = 0.1;
        let mesh = BuiltMesh {
            version: MESH_VERSION,
            block: None,
            cylinder_sector: None,
            solid_cylinder: None,
            hollow_sphere: Some(HollowSphere {
                inner_radius_m: inner,
                outer_radius_m: outer,
                angular_divisions: 6,
                layers: vec![Layer {
                    name: "body".into(),
                    divisions: 6,
                }],
                element: HexahedronOrder::Hexahedron20,
                faces: BTreeMap::from([
                    (SphereFace::Inner, "inner".into()),
                    (SphereFace::Outer, "outer".into()),
                    (SphereFace::XSymmetry, "sym_x".into()),
                    (SphereFace::YSymmetry, "sym_y".into()),
                    (SphereFace::ZSymmetry, "sym_z".into()),
                ]),
            }),
            pipe_wedge: None,
            annulus: None,
            parts: Vec::new(),
        };
        mesh.validate().unwrap();
        let solid = mesh.solid("test".into()).unwrap();
        let (volume, min_vol) = total_volume_and_min(&solid);
        assert!(
            min_vol > 0.,
            "expected positive element volume, got {min_vol}"
        );
        let exact_volume = PI * (outer.powi(3) - inner.powi(3)) / 6.;
        assert!(
            (volume / exact_volume - 1.).abs() < 0.015,
            "volume {volume} vs exact {exact_volume}"
        );
        let quality = mesh_quality(&solid.points, &solid.elements).unwrap();
        assert!(
            quality.minimum_scaled_jacobian > 0.5,
            "poor jacobian {}",
            quality.minimum_scaled_jacobian
        );
        let area = |name: &str| {
            solid
                .surfaces
                .iter()
                .find(|surface| surface.name.as_str() == name)
                .unwrap()
                .measure
                .area
        };
        let exact_inner = 0.5 * PI * inner * inner;
        let exact_outer = 0.5 * PI * outer * outer;
        let exact_sym = 0.25 * PI * (outer * outer - inner * inner);
        assert!((area("inner") / exact_inner - 1.).abs() < 0.015);
        assert!((area("outer") / exact_outer - 1.).abs() < 0.015);
        assert!((area("sym_x") / exact_sym - 1.).abs() < 0.015);
        assert!((area("sym_y") / exact_sym - 1.).abs() < 0.015);
        assert!((area("sym_z") / exact_sym - 1.).abs() < 0.015);
    }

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
            grading: None,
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
