use crate::{RegionKind, RegionName, SolveError, geometry::*};
use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

pub(crate) const FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]];
pub(crate) const EDGES: [[usize; 2]; 6] = [[0, 1], [1, 2], [2, 0], [0, 3], [1, 3], [2, 3]];
const TETRAHEDRON_FACES: [&[usize]; 4] = [&FACES[0], &FACES[1], &FACES[2], &FACES[3]];
const WEDGE_FACES: [&[usize]; 5] = [
    &[0, 1, 2],
    &[3, 5, 4],
    &[0, 3, 4, 1],
    &[1, 4, 5, 2],
    &[2, 5, 3, 0],
];
const NO_CORNER: u32 = u32::MAX;
const VTK_TETRA: u8 = 10;
const VTK_WEDGE: u8 = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Element {
    Tetrahedron4,
    Tetrahedron10,
    Wedge6,
}

impl Element {
    pub const fn nodes(self) -> usize {
        match self {
            Self::Tetrahedron4 => 4,
            Self::Tetrahedron10 => 10,
            Self::Wedge6 => 6,
        }
    }

    pub const fn order(self) -> u8 {
        match self {
            Self::Tetrahedron4 | Self::Wedge6 => 1,
            Self::Tetrahedron10 => 2,
        }
    }

    pub(crate) const fn corners(self) -> usize {
        match self {
            Self::Tetrahedron4 | Self::Tetrahedron10 => 4,
            Self::Wedge6 => 6,
        }
    }

    pub(crate) const fn faces(self) -> &'static [&'static [usize]] {
        match self {
            Self::Tetrahedron4 | Self::Tetrahedron10 => &TETRAHEDRON_FACES,
            Self::Wedge6 => &WEDGE_FACES,
        }
    }

    const fn vtk_type(self) -> u8 {
        match self {
            Self::Tetrahedron4 | Self::Tetrahedron10 => VTK_TETRA,
            Self::Wedge6 => VTK_WEDGE,
        }
    }

    fn volume(self, points: &[Vector]) -> f64 {
        match self {
            Self::Tetrahedron4 | Self::Tetrahedron10 => {
                tetrahedron_volume([0, 1, 2, 3].map(|local| points[local]))
            }
            Self::Wedge6 => PolyhedronMeasure::of(self, points).volume,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellFace(pub u32, pub u8);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoundaryRegion {
    pub name: String,
    pub faces: Vec<CellFace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeRegion {
    pub name: String,
    pub cells: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RegionSummary {
    pub name: String,
    pub kind: RegionKind,
    pub elements: usize,
    pub measure: f64,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshParts {
    pub element: Element,
    pub points: Vec<[f64; 3]>,
    pub connectivity: Vec<u32>,
    pub boundaries: Vec<BoundaryRegion>,
    pub volumes: Vec<VolumeRegion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "MeshParts", into = "MeshParts")]
pub struct VolumeMesh {
    parts: MeshParts,
    internal: Vec<InternalFace>,
    unassigned: Vec<CellFace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct InternalFace {
    pub owner: u32,
    pub neighbour: u32,
    pub face: u8,
}

impl From<VolumeMesh> for MeshParts {
    fn from(mesh: VolumeMesh) -> Self {
        mesh.parts
    }
}

impl TryFrom<MeshParts> for VolumeMesh {
    type Error = SolveError;

    fn try_from(parts: MeshParts) -> Result<Self, SolveError> {
        let invalid = |message: String| SolveError::InvalidMesh(message);
        let nodes = parts.element.nodes();
        let count = parts.connectivity.len() / nodes;
        if count == 0 || !parts.connectivity.len().is_multiple_of(nodes) {
            return Err(invalid("mesh has no complete volume elements".into()));
        }
        if u32::try_from(parts.connectivity.len()).is_err()
            || u32::try_from(parts.points.len()).is_err()
        {
            return Err(invalid("mesh exceeds 32-bit indexing".into()));
        }
        if parts
            .points
            .iter()
            .flatten()
            .any(|value| !value.is_finite())
        {
            return Err(invalid("mesh has a nonfinite point".into()));
        }
        let mut used = vec![false; parts.points.len()];
        for &node in &parts.connectivity {
            *used
                .get_mut(node as usize)
                .ok_or_else(|| invalid(format!("mesh refers to missing point {node}")))? = true;
        }
        if used.contains(&false) {
            return Err(invalid("mesh has a point that no element uses".into()));
        }
        for (index, cell) in parts.connectivity.chunks_exact(nodes).enumerate() {
            let corners: Vec<_> = cell
                .iter()
                .map(|&node| parts.points[node as usize])
                .collect();
            if parts.element.volume(&corners) <= 0. {
                return Err(invalid(format!("element {index} is inverted or flat")));
            }
        }
        require_region_names(
            parts
                .boundaries
                .iter()
                .map(|region| region.name.as_str())
                .chain(parts.volumes.iter().map(|region| region.name.as_str())),
        )?;

        let mut assigned = vec![false; count];
        for region in &parts.volumes {
            if region.cells.is_empty() {
                return Err(invalid(format!("volume region {} is empty", region.name)));
            }
            for &cell in &region.cells {
                match assigned.get_mut(cell as usize) {
                    Some(slot) if !*slot => *slot = true,
                    _ => {
                        return Err(invalid(format!(
                            "volume region {} has a missing or shared element {cell}",
                            region.name
                        )));
                    }
                }
            }
        }
        if assigned.contains(&false) {
            return Err(invalid("an element belongs to no volume region".into()));
        }

        let (internal, open) = topology(&parts.connectivity, parts.element)?;
        let mut boundary: BTreeSet<_> = open.into_values().collect();
        require_named_bodies(&body_of_cells(count, &internal), &parts.volumes)?;
        for region in &parts.boundaries {
            if region.faces.is_empty() {
                return Err(invalid(format!("boundary region {} is empty", region.name)));
            }
            for face in &region.faces {
                if !boundary.remove(face) {
                    return Err(invalid(format!(
                        "boundary region {} has an internal, missing or shared face",
                        region.name
                    )));
                }
            }
        }
        Ok(Self {
            parts,
            internal,
            unassigned: boundary.into_iter().collect(),
        })
    }
}

pub(crate) type FaceKey = [u32; 4];
type Topology = (Vec<InternalFace>, HashMap<FaceKey, CellFace>);

pub(crate) fn topology(connectivity: &[u32], element: Element) -> Result<Topology, SolveError> {
    let mut open = HashMap::new();
    let mut internal = Vec::new();
    let mut closed = HashSet::new();
    for (cell, corners) in (0_u32..).zip(connectivity.chunks_exact(element.nodes())) {
        for (face, locals) in (0_u8..).zip(element.faces()) {
            let key = face_key(locals.iter().map(|&local| corners[local]));
            if closed.contains(&key) {
                return Err(SolveError::InvalidMesh(
                    "more than two elements share a face".into(),
                ));
            }
            if let Some(CellFace(owner, face)) = open.remove(&key) {
                closed.insert(key);
                internal.push(InternalFace {
                    owner,
                    neighbour: cell,
                    face,
                });
            } else {
                open.insert(key, CellFace(cell, face));
            }
        }
    }
    internal.sort_unstable();
    Ok((internal, open))
}

fn body_of_cells(cells: usize, internal: &[InternalFace]) -> Vec<usize> {
    fn root(parents: &mut [usize], mut cell: usize) -> usize {
        while parents[cell] != cell {
            parents[cell] = parents[parents[cell]];
            cell = parents[cell];
        }
        cell
    }
    let mut parents: Vec<_> = (0..cells).collect();
    for face in internal {
        let owner = root(&mut parents, face.owner as usize);
        let neighbour = root(&mut parents, face.neighbour as usize);
        parents[neighbour] = owner;
    }
    (0..cells).map(|cell| root(&mut parents, cell)).collect()
}

fn require_named_bodies(bodies: &[usize], volumes: &[VolumeRegion]) -> Result<(), SolveError> {
    for region in volumes {
        let found: BTreeSet<_> = region
            .cells
            .iter()
            .map(|&cell| bodies[cell as usize])
            .collect();
        if found.len() > 1 {
            return Err(SolveError::InvalidMesh(format!(
                "volume region {} has {} disconnected bodies. Solids must share their interfaces, or each needs its own volume region",
                region.name,
                found.len()
            )));
        }
    }
    Ok(())
}

pub(crate) fn face_key(corners: impl Iterator<Item = u32>) -> FaceKey {
    let mut key = [NO_CORNER; 4];
    for (slot, corner) in key.iter_mut().zip(corners) {
        *slot = corner;
    }
    key.sort_unstable();
    key
}

pub(crate) fn require_region_names<'a>(
    names: impl Iterator<Item = &'a str>,
) -> Result<(), SolveError> {
    let mut seen = BTreeSet::new();
    for name in names {
        RegionName::new("region", name)
            .map_err(|error| SolveError::InvalidMesh(error.to_string()))?;
        if !seen.insert(name.to_ascii_uppercase()) {
            return Err(SolveError::InvalidMesh(format!(
                "region name {name} is used twice; names ignore case"
            )));
        }
    }
    Ok(())
}

impl VolumeMesh {
    pub(crate) fn require_one_body(&self) -> Result<(), SolveError> {
        let cells = self.parts.connectivity.len() / self.parts.element.nodes();
        let bodies: BTreeSet<_> = body_of_cells(cells, &self.internal).into_iter().collect();
        if bodies.len() == 1 {
            return Ok(());
        }
        Err(SolveError::InvalidMesh(format!(
            "a flow needs one connected region, and this mesh has {} disconnected bodies",
            bodies.len()
        )))
    }

    pub fn element(&self) -> Element {
        self.parts.element
    }

    pub fn points(&self) -> &[[f64; 3]] {
        &self.parts.points
    }

    pub fn boundaries(&self) -> &[BoundaryRegion] {
        &self.parts.boundaries
    }

    pub fn volumes(&self) -> &[VolumeRegion] {
        &self.parts.volumes
    }

    pub fn cells(&self) -> impl ExactSizeIterator<Item = &[u32]> {
        self.parts
            .connectivity
            .chunks_exact(self.parts.element.nodes())
    }

    pub fn unassigned_faces(&self) -> &[CellFace] {
        &self.unassigned
    }

    pub(crate) fn internal_faces(&self) -> &[InternalFace] {
        &self.internal
    }

    pub(crate) fn cell(&self, index: u32) -> &[u32] {
        let nodes = self.parts.element.nodes();
        &self.parts.connectivity[index as usize * nodes..][..nodes]
    }

    pub fn face_corners(&self, CellFace(cell, face): CellFace) -> Vec<u32> {
        let nodes = self.cell(cell);
        self.parts.element.faces()[usize::from(face)]
            .iter()
            .map(|&local| nodes[local])
            .collect()
    }

    pub fn face_nodes(&self, face: CellFace) -> Vec<u32> {
        let cell = self.cell(face.0);
        let mut nodes = self.face_corners(face);
        if self.parts.element == Element::Tetrahedron10 {
            let locals = FACES[usize::from(face.1)];
            nodes.extend([(0, 1), (1, 2), (2, 0)].map(|(a, b)| {
                let edge = EDGES
                    .iter()
                    .position(|edge| edge.contains(&locals[a]) && edge.contains(&locals[b]))
                    .expect("tetrahedron faces are bounded by tetrahedron edges");
                cell[4 + edge]
            }));
        }
        nodes
    }

    pub fn boundary_nodes(&self, region: &BoundaryRegion) -> BTreeSet<u32> {
        region
            .faces
            .iter()
            .flat_map(|&face| self.face_nodes(face))
            .collect()
    }

    pub(crate) fn face_points(&self, face: CellFace) -> Vec<Vector> {
        self.face_corners(face)
            .into_iter()
            .map(|node| self.parts.points[node as usize])
            .collect()
    }

    pub(crate) fn face_area(&self, face: CellFace) -> f64 {
        norm(polygon_area_and_centre(&self.face_points(face)).0)
    }

    pub(crate) fn corner_points(&self, cell: &[u32]) -> Vec<Vector> {
        cell[..self.parts.element.corners()]
            .iter()
            .map(|&node| self.parts.points[node as usize])
            .collect()
    }

    pub fn regions(&self) -> Vec<RegionSummary> {
        let boundaries = self.parts.boundaries.iter().map(|region| RegionSummary {
            name: region.name.clone(),
            kind: RegionKind::Boundary,
            elements: region.faces.len(),
            measure: region.faces.iter().map(|&face| self.face_area(face)).sum(),
            unit: "m²".into(),
        });
        let volumes = self.parts.volumes.iter().map(|region| RegionSummary {
            name: region.name.clone(),
            kind: RegionKind::Volume,
            elements: region.cells.len(),
            measure: region
                .cells
                .iter()
                .map(|&cell| {
                    self.parts
                        .element
                        .volume(&self.corner_points(self.cell(cell)))
                })
                .sum(),
            unit: "m³".into(),
        });
        boundaries.chain(volumes).collect()
    }

    pub fn dataset(&self, generation: u64) -> Result<Dataset, SolveError> {
        let count = self.cells().len();
        let corners = self.parts.element.corners();
        let mut region = vec![0_u32; count];
        for (index, volume) in (0_u32..).zip(&self.parts.volumes) {
            for &cell in &volume.cells {
                region[cell as usize] = index;
            }
        }
        let cells = CellBlock {
            types: vec![self.parts.element.vtk_type(); count].into(),
            offsets: (1..=count as u64)
                .map(|cell| corners as u64 * cell)
                .collect(),
            connectivity: self
                .cells()
                .flat_map(|cell| cell[..corners].iter().map(|&node| u64::from(node)))
                .collect(),
        };
        Dataset::new(
            generation,
            self.parts.points.clone(),
            cells,
            vec![Field {
                name: "volume_region".into(),
                association: Association::Cell,
                components: 1,
                values: NumericBuffer::U32(region.into()),
            }],
        )
        .map_err(|error| SolveError::Failed(error.to_string()))
    }
}

pub(crate) fn tetrahedron_volume([a, b, c, d]: [[f64; 3]; 4]) -> f64 {
    dot(cross(subtract(b, a), subtract(c, a)), subtract(d, a)) / 6.
}

pub(crate) struct PolyhedronMeasure {
    pub(crate) volume: f64,
    pub(crate) centre: Vector,
}

impl PolyhedronMeasure {
    pub(crate) fn of(element: Element, points: &[Vector]) -> Self {
        let faces: Vec<_> = element
            .faces()
            .iter()
            .map(|face| {
                let corners: Vec<_> = face.iter().map(|&local| points[local]).collect();
                polygon_area_and_centre(&corners)
            })
            .collect();
        let hub = centroid(faces.iter().map(|(_, centre)| *centre)).unwrap_or_default();
        let mut volume = 0.;
        let mut weighted = [0.; 3];
        for (area, centre) in faces {
            let pyramid = dot(area, subtract(centre, hub)) / 3.;
            volume += pyramid;
            weighted = add(
                weighted,
                scale(add(scale(centre, 0.75), scale(hub, 0.25)), pyramid),
            );
        }
        Self {
            volume,
            centre: if volume > 0. {
                scale(weighted, 1. / volume)
            } else {
                hub
            },
        }
    }
}
