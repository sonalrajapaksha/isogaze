use crate::{
    BuiltMesh, CaseError, MeshRegion, RegionKind, RegionName, SolveError,
    faces::{SurfaceMeasure, integrate},
    geometry::{Vector, dot},
    solid::Elements,
    tetmesh::TetMesh,
};
use isogaze_core::graph::CancellationToken;
use std::{
    collections::{BTreeSet, HashSet},
    path::Path,
};

const HEXAHEDRON_SIDES: [[usize; 8]; 6] = [
    [0, 3, 2, 1, 11, 10, 9, 8],
    [4, 5, 6, 7, 12, 13, 14, 15],
    [0, 1, 5, 4, 8, 17, 12, 16],
    [1, 2, 6, 5, 9, 18, 13, 17],
    [2, 3, 7, 6, 10, 19, 14, 18],
    [3, 0, 4, 7, 11, 16, 15, 19],
];
const TETRAHEDRON_SIDES: [[usize; 6]; 4] = [
    [0, 2, 1, 6, 5, 4],
    [0, 1, 3, 4, 8, 7],
    [1, 2, 3, 5, 9, 8],
    [2, 0, 3, 6, 7, 9],
];

#[derive(Debug, Clone)]
pub(crate) struct SolidSurface {
    pub(crate) name: RegionName,
    pub(crate) sides: Vec<(usize, usize)>,
    pub(crate) measure: SurfaceMeasure,
}

#[derive(Debug, Clone)]
pub(crate) struct SolidMesh {
    pub(crate) points: Vec<Vector>,
    pub(crate) elements: Elements,
    pub(crate) volumes: Vec<(RegionName, Vec<usize>)>,
    pub(crate) surfaces: Vec<SolidSurface>,
    pub(crate) sha256: String,
}

pub(crate) fn side_nodes(elements: &Elements, element: usize, side: usize) -> Vec<usize> {
    let pick = |cell: &[usize], locals: &[usize]| locals.iter().map(|&local| cell[local]).collect();
    match elements {
        Elements::Hexahedra(cells) => pick(&cells[element], &HEXAHEDRON_SIDES[side][..4]),
        Elements::QuadraticHexahedra(cells) => pick(&cells[element], &HEXAHEDRON_SIDES[side]),
        Elements::QuadraticTetrahedra(cells) => pick(&cells[element], &TETRAHEDRON_SIDES[side]),
    }
}

impl SolidMesh {
    pub(crate) fn read(path: &Path, token: &CancellationToken) -> Result<Self, SolveError> {
        if path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.ends_with(".import.json"))
        {
            return crate::model_import::convert::read(path);
        }
        if BuiltMesh::is_document(path) {
            let (mesh, sha256) = BuiltMesh::read_hashed(path)?;
            return Ok(mesh.solid(sha256)?);
        }
        Ok(TetMesh::read(path, token)?.into())
    }

    pub(crate) fn sides_per_element(&self) -> usize {
        match self.elements {
            Elements::Hexahedra(_) | Elements::QuadraticHexahedra(_) => HEXAHEDRON_SIDES.len(),
            Elements::QuadraticTetrahedra(_) => TETRAHEDRON_SIDES.len(),
        }
    }

    pub(crate) fn boundary_nodes(&self) -> BTreeSet<usize> {
        let mut single: HashSet<Vec<usize>> = HashSet::new();
        for element in 0..self.elements.len() {
            for side in 0..self.sides_per_element() {
                let mut nodes = side_nodes(&self.elements, element, side);
                nodes.sort_unstable();
                if !single.remove(&nodes) {
                    single.insert(nodes);
                }
            }
        }
        single.into_iter().flatten().collect()
    }

    pub(crate) fn element_volumes(&self) -> Vec<f64> {
        (0..self.elements.len())
            .map(|element| {
                let mut volume = 0.;
                for side in 0..self.sides_per_element() {
                    let face = side_nodes(&self.elements, element, side);
                    integrate(&self.points, &face, |point| {
                        volume += dot(point.position, point.area) / 3.;
                    });
                }
                volume
            })
            .collect()
    }

    pub(crate) fn regions(&self) -> Vec<MeshRegion> {
        let region = |name: &RegionName, kind| MeshRegion {
            name: name.clone(),
            kind,
        };
        self.surfaces
            .iter()
            .map(|surface| region(&surface.name, RegionKind::Boundary))
            .chain(
                self.volumes
                    .iter()
                    .map(|(name, _)| region(name, RegionKind::Volume)),
            )
            .collect()
    }

    pub(crate) fn surface(&self, name: &RegionName) -> Result<&SolidSurface, CaseError> {
        self.surface_by_str(name.as_str())
    }

    pub(crate) fn surface_by_str(&self, name: &str) -> Result<&SolidSurface, CaseError> {
        self.surfaces
            .iter()
            .find(|surface| surface.name.as_str() == name)
            .ok_or_else(|| CaseError::UnknownRegion {
                region: name.to_string(),
            })
    }
}

impl From<TetMesh> for SolidMesh {
    fn from(mesh: TetMesh) -> Self {
        let elements = Elements::QuadraticTetrahedra(mesh.elements.clone());
        let surfaces = mesh
            .surfaces
            .iter()
            .map(|surface| {
                let faces: Vec<_> = surface
                    .sides
                    .iter()
                    .map(|&(element, side)| side_nodes(&elements, element, side))
                    .collect();
                let mut measure = SurfaceMeasure::of(&mesh.points, &faces);
                measure.node_share = mesh.share(surface).node_share;
                SolidSurface {
                    name: surface.name.clone(),
                    sides: surface.sides.clone(),
                    measure,
                }
            })
            .collect();
        Self {
            points: mesh.points,
            elements,
            volumes: mesh.volumes,
            surfaces,
            sha256: mesh.sha256,
        }
    }
}
