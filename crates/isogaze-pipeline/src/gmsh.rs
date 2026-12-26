pub(crate) mod geo;
mod msh;
pub(crate) mod solids;
#[cfg(test)]
mod tests;

use crate::{
    CaseError, DISK_BYTES, Docker, MeshRegion, RegionKind, RegionName, SolveError, SolveLimits,
    Solver,
    docker::{ContainerJob, Staging, native_platform, tree_bytes},
    mesh::{Element, RegionSummary, VolumeMesh, require_region_names},
    mesh_export::{write_calculix_mesh, write_poly_mesh},
    mesh_quality::MeshQuality,
    parent_directory, publish_artifact, publish_directory,
};
use isogaze_core::{
    graph::{CancellationToken, CostClass, PipelineStage, PortType, StageOperation},
    project::sha256_bytes,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    time::Instant,
};

pub const GMSH_IMAGE: &str =
    "dolfinx/dev-env@sha256:26cba2e85b7899e2938ff67fcc725a61a1c08ecb7d64455a223ea002f8de4436";
pub const GMSH_VERSION: &str = "4.15.2";
pub const GMSH_KERNEL: &str = "OpenCASCADE 7.9.3";
pub(crate) const REPORTED_GMSH_VERSION: &str = "4.15.2-git";
pub(crate) const REPORTED_OCC_VERSION: &str = "7.9.3";

const ARTIFACT_VERSION: u32 = 1;
const REQUEST_VERSION: u32 = 1;
pub(crate) const MAX_REQUEST_BYTES: u64 = 1 << 20;
const MAX_STEP_BYTES: u64 = 16 * 1024 * 1024;
const MAX_GEO_BYTES: u64 = 1024 * 1024;
const EXPORT_BYTES: u64 = DISK_BYTES / 2;
const MAX_REGIONS: usize = 4096;
const MAX_SWEEP_LAYERS: u32 = 10_000;
const EDGES_PER_TURN: std::ops::RangeInclusive<u32> = 6..=10_000;
const DEFAULT_SELECTION_TOLERANCE_M: f64 = 1e-6;
pub(crate) const INVALID_REQUEST_EXIT: i32 = 65;
const RELOCATE: &str = include_str!("gmsh/relocate.py");
const CURVED: &str = include_str!("gmsh/curved.py");
const REPAIR: &str = include_str!("gmsh/repair.py");
const PLACES: &str = include_str!("gmsh/places.py");
const MESH: &str = include_str!("gmsh/mesh.py");
const ENVELOPE: &str = include_str!("gmsh/envelope.py");
const SINGLE: &str = include_str!("gmsh/single.py");
const MESHER: [&str; 6] = [RELOCATE, CURVED, REPAIR, PLACES, MESH, SINGLE];
const SCRIPT: &str = r#"
exec 2>&1
TIMEFORMAT="isogaze_compute_seconds %R"
time python3 -I /input/mesh.py
"#;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeshRequest {
    pub version: u32,
    pub geometry: PathBuf,
    pub solver: Solver,
    pub maximum_size_m: f64,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub region_sizes_m: std::collections::BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refined_places: Vec<crate::RefinedPlace>,
    #[serde(default = "default_selection_tolerance")]
    pub selection_tolerance_m: f64,
    #[serde(default)]
    pub boundaries: Vec<BoundarySelection>,
    #[serde(default)]
    pub volumes: Vec<VolumeSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep: Option<Sweep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges_per_turn: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joins_bodies: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sweep {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers: Option<u32>,
}

const fn default_selection_tolerance() -> f64 {
    DEFAULT_SELECTION_TOLERANCE_M
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundarySelection {
    pub name: String,
    pub select: BoundarySelector,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VolumeSelection {
    pub name: String,
    pub select: VolumeSelector,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FacePlace {
    pub area_m2: f64,
    pub centre_m: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<BodyPlace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BodyPlace {
    pub volume_m3: f64,
    pub centre_m: [f64; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum BoundarySelector {
    CadFace {
        area_m2: f64,
        centre_m: [f64; 3],
    },
    Plane {
        axis: Axis,
        at_m: f64,
    },
    Box {
        minimum_m: [f64; 3],
        maximum_m: [f64; 3],
    },
    Region {},
    Faces {
        faces: Vec<FacePlace>,
    },
    Remaining {},
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum VolumeSelector {
    Body {
        volume_m3: f64,
        centre_m: [f64; 3],
    },
    Box {
        minimum_m: [f64; 3],
        maximum_m: [f64; 3],
    },
    Remaining {},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

impl MeshRequest {
    pub fn element(&self) -> Element {
        match self.solver {
            Solver::OpenFoam if self.sweep.is_some() => Element::Wedge6,
            Solver::OpenFoam => Element::Tetrahedron4,
            Solver::Calculix | Solver::Elmer | Solver::CodeAster => Element::Tetrahedron10,
        }
    }

    fn validate(&self) -> Result<(), SolveError> {
        if self.version != REQUEST_VERSION {
            return Err(SolveError::Unsupported(format!(
                "mesh request version {}",
                self.version
            )));
        }
        if ![self.maximum_size_m, self.selection_tolerance_m]
            .iter()
            .all(|value| value.is_finite() && *value > 0.)
        {
            return Err(SolveError::InvalidMesh(
                "maximum_size_m and selection_tolerance_m must be positive".into(),
            ));
        }
        if !self.region_sizes_m.is_empty() {
            let known: std::collections::BTreeSet<_> = self
                .boundaries
                .iter()
                .map(|b| b.name.as_str())
                .chain(self.volumes.iter().map(|v| v.name.as_str()))
                .collect();
            if self.sweep.is_some()
                || self.region_sizes_m.iter().any(|(name, &size)| {
                    !known.contains(name.as_str())
                        || !size.is_finite()
                        || size <= 0.
                        || size > self.maximum_size_m
                })
            {
                return Err(SolveError::InvalidMesh("Local mesh sizes need a selected region and a positive size up to the bulk limit on an unswept volume".into()));
            }
        }
        if !self.refined_places.is_empty()
            && (self.sweep.is_some()
                || self.refined_places.len() > crate::refined_places::MOST_PLACES
                || !self
                    .refined_places
                    .iter()
                    .all(|place| place.is_valid(self.maximum_size_m)))
        {
            return Err(SolveError::InvalidMesh(format!(
                "refined_places takes up to {} places on an unswept volume, each with a finite place, a reach of zero or more and a positive size up to maximum_size_m",
                crate::refined_places::MOST_PLACES
            )));
        }
        if self.boundaries.len() + self.volumes.len() > MAX_REGIONS {
            return Err(SolveError::InvalidMesh(format!(
                "a mesh request may select at most {MAX_REGIONS} regions"
            )));
        }
        if let Some(edges) = self.edges_per_turn
            && !EDGES_PER_TURN.contains(&edges)
        {
            return Err(SolveError::InvalidMesh(format!(
                "edges_per_turn is {edges} and must be from {} to {}",
                EDGES_PER_TURN.start(),
                EDGES_PER_TURN.end()
            )));
        }
        if let Some(sweep) = &self.sweep {
            if self.solver != Solver::OpenFoam {
                return Err(SolveError::Unsupported(
                    "a swept mesh has linear prisms, which only open_foam accepts".into(),
                ));
            }
            if sweep.layers.is_none() && self.edges_per_turn.is_none() {
                return Err(SolveError::InvalidMesh(
                    "a sweep without layers needs edges_per_turn, which sets them".into(),
                ));
            }
            if sweep
                .layers
                .is_some_and(|layers| !(1..=MAX_SWEEP_LAYERS).contains(&layers))
                || sweep.from == sweep.to
            {
                return Err(SolveError::InvalidMesh(format!(
                    "a sweep needs two different boundary regions and 1 to {MAX_SWEEP_LAYERS} layers"
                )));
            }
        }
        for region in &self.boundaries {
            if let BoundarySelector::CadFace { area_m2, centre_m } = region.select
                && (!area_m2.is_finite()
                    || area_m2 <= 0.
                    || centre_m.iter().any(|x| !x.is_finite()))
            {
                return Err(SolveError::InvalidMesh(
                    "A CAD face needs a positive area and a finite centre".into(),
                ));
            }
            if let BoundarySelector::Faces { faces } = &region.select {
                for body in faces.iter().filter_map(|face| face.body) {
                    if self.joins_bodies {
                        return Err(SolveError::InvalidMesh(format!(
                            "region {} names the body of a face, which needs joins_bodies: false",
                            region.name
                        )));
                    }
                    if !body.volume_m3.is_finite()
                        || body.volume_m3 <= 0.
                        || body.centre_m.iter().any(|x| !x.is_finite())
                    {
                        return Err(SolveError::InvalidMesh(
                            "The body of a face needs a positive volume and a finite centre".into(),
                        ));
                    }
                }
            }
        }
        let boxes = self
            .boundaries
            .iter()
            .filter_map(|region| match region.select {
                BoundarySelector::Box {
                    minimum_m,
                    maximum_m,
                } => Some((minimum_m, maximum_m)),
                _ => None,
            })
            .chain(
                self.volumes
                    .iter()
                    .filter_map(|region| match region.select {
                        VolumeSelector::Box {
                            minimum_m,
                            maximum_m,
                        } => Some((minimum_m, maximum_m)),
                        VolumeSelector::Remaining {} | VolumeSelector::Body { .. } => None,
                    }),
            );
        for (minimum, maximum) in boxes {
            if !minimum
                .iter()
                .zip(&maximum)
                .all(|(low, high)| low.is_finite() && high.is_finite() && low <= high)
            {
                return Err(SolveError::InvalidMesh(
                    "a selection box needs finite corners with minimum_m at most maximum_m".into(),
                ));
            }
        }
        let remaining_boundaries = self
            .boundaries
            .iter()
            .filter(|region| region.select == BoundarySelector::Remaining {})
            .count();
        let remaining_volumes = self
            .volumes
            .iter()
            .filter(|region| region.select == VolumeSelector::Remaining {})
            .count();
        if remaining_boundaries > 1 || remaining_volumes > 1 {
            return Err(SolveError::InvalidMesh(
                "only one boundary region and one volume region may select the remainder".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GeometryFormat {
    Step,
    GmshGeo,
    Part,
    Brep,
}

impl GeometryFormat {
    pub(crate) fn of(path: &Path) -> Result<Self, SolveError> {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some("step" | "stp") => Ok(Self::Step),
            Some("geo") => Ok(Self::GmshGeo),
            Some("part") => Ok(Self::Part),
            _ => Err(SolveError::Unsupported(
                "geometry must be a .step, .stp, .geo or .part file".into(),
            )),
        }
    }

    const fn staged_name(self) -> &'static str {
        match self {
            Self::Step | Self::Part => "geometry.step",
            Self::GmshGeo => "geometry.geo",
            Self::Brep => "geometry.brep",
        }
    }

    pub(crate) const fn byte_limit(self) -> u64 {
        match self {
            Self::Step | Self::Part | Self::Brep => MAX_STEP_BYTES,
            Self::GmshGeo => MAX_GEO_BYTES,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MeshJob {
    pub(crate) solid_quality: Option<[f64; 2]>,
    pub(crate) cell_limit: Option<u64>,
    pub(crate) aimed_cells: Option<u64>,
    pub(crate) size_floor_m: Option<f64>,
    wall_spacing_m: Option<f64>,
    refinement_centre_m: Option<[f64; 3]>,
    request: MeshRequest,
    format: GeometryFormat,
    source_sha256: String,
    staged: Vec<u8>,
    boundary_names: Vec<String>,
    volume_names: Vec<String>,
}

impl MeshJob {
    pub(crate) fn shape_sha256(&self) -> String {
        sha256_bytes(&self.staged)
    }

    pub fn read(path: &Path) -> Result<Self, SolveError> {
        Self::read_hashed(path).map(|(job, _)| job)
    }

    pub(crate) fn read_hashed(path: &Path) -> Result<(Self, String), SolveError> {
        let bytes = read_bounded(path, MAX_REQUEST_BYTES)?;
        let request: MeshRequest = serde_json::from_slice(&bytes)
            .map_err(|error| SolveError::InvalidMesh(error.to_string()))?;
        let job = Self::new(request, parent_directory(path))?;
        Ok((job, sha256_bytes(&bytes)))
    }

    pub fn new(request: MeshRequest, geometry_root: &Path) -> Result<Self, SolveError> {
        request.validate()?;
        let format = GeometryFormat::of(&request.geometry)?;
        let source = resolve_geometry(&request.geometry, geometry_root)?;
        let bytes = read_bounded(&source, format.byte_limit())?;
        let source_sha256 = sha256_bytes(&bytes);
        let bytes = match format {
            GeometryFormat::Part => crate::draft::PartDocument::step(&bytes)?,
            _ => bytes,
        };
        let (staged, boundary_names, volume_names) = match format {
            GeometryFormat::Brep => (bytes, Vec::new(), Vec::new()),
            GeometryFormat::Step | GeometryFormat::Part => {
                if !bytes.trim_ascii_start().starts_with(b"ISO-10303-21;") {
                    return Err(SolveError::InvalidMesh(
                        "geometry is not a STEP file: it lacks the ISO-10303-21 header".into(),
                    ));
                }
                (bytes, Vec::new(), Vec::new())
            }
            GeometryFormat::GmshGeo => {
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| SolveError::InvalidMesh("gmsh geometry is not UTF-8".into()))?;
                let accepted = geo::accept(text)?;
                (
                    accepted.text.into_bytes(),
                    accepted.boundaries.into_iter().collect(),
                    accepted.volumes.into_iter().collect(),
                )
            }
        };
        Self::of_geometry(
            request,
            format,
            source_sha256,
            staged,
            boundary_names,
            volume_names,
        )
    }

    pub(crate) fn of_solid(request: MeshRequest, brep: Vec<u8>) -> Result<Self, SolveError> {
        request.validate()?;
        let sha256 = sha256_bytes(&brep);
        Self::of_geometry(
            request,
            GeometryFormat::Brep,
            sha256,
            brep,
            Vec::new(),
            Vec::new(),
        )
    }

    fn of_geometry(
        request: MeshRequest,
        format: GeometryFormat,
        source_sha256: String,
        staged: Vec<u8>,
        mut boundary_names: Vec<String>,
        mut volume_names: Vec<String>,
    ) -> Result<Self, SolveError> {
        boundary_names.extend(request.boundaries.iter().map(|region| region.name.clone()));
        volume_names.extend(request.volumes.iter().map(|region| region.name.clone()));
        require_region_names(
            boundary_names
                .iter()
                .chain(&volume_names)
                .map(String::as_str),
        )?;
        if let Some(sweep) = &request.sweep
            && let Some(name) = [&sweep.from, &sweep.to]
                .into_iter()
                .find(|name| !boundary_names.contains(name))
        {
            return Err(SolveError::InvalidMesh(format!(
                "the sweep refers to {name}, which is not a boundary region"
            )));
        }
        if volume_names.is_empty() {
            return Err(SolveError::InvalidMesh(
                "at least one volume region is needed".into(),
            ));
        }
        Ok(Self {
            request,
            format,
            source_sha256,
            wall_spacing_m: None,
            solid_quality: None,
            cell_limit: None,
            aimed_cells: None,
            size_floor_m: None,
            refinement_centre_m: None,
            staged,
            boundary_names,
            volume_names,
        })
    }

    pub fn refine_worst(mut self, previous: &MeshResult, budget: u64) -> Result<Self, SolveError> {
        if self.request.solver != Solver::Calculix
            || previous.provenance.geometry_sha256 != self.source_sha256
            || previous.provenance.request != self.request
        {
            return Err(SolveError::InvalidMesh(
                "Local refinement requires the same solid request and source digest".into(),
            ));
        }
        let worst = previous.worst_tetrahedron().ok_or_else(|| {
            SolveError::InvalidMesh("No quadratic tetrahedron can be located".into())
        })?;
        let spacing = previous.provenance.request.maximum_size_m;
        let mut predicted = previous.mesh.cells().len() as f64;
        for cell in previous.mesh.cells() {
            let mut low = [f64::INFINITY; 3];
            let mut high = [f64::NEG_INFINITY; 3];
            for &id in cell {
                let point = previous.mesh.points()[id as usize];
                for axis in 0..3 {
                    low[axis] = low[axis].min(point[axis]);
                    high[axis] = high[axis].max(point[axis]);
                }
            }
            let nearest = std::array::from_fn(|i| worst.centre_m[i].clamp(low[i], high[i]));
            let distance =
                crate::geometry::norm(crate::geometry::subtract(nearest, worst.centre_m));
            let fraction = (0.5 + (distance / spacing - 1.).max(0.) / 4.).min(1.);
            predicted += fraction.powi(-3) - 1.;
        }
        if !predicted.is_finite() || predicted.ceil() > budget as f64 {
            return Err(SolveError::InvalidMesh(format!(
                "A local retry is estimated at {:.0} cells against {budget}",
                predicted.ceil()
            )));
        }
        self.refinement_centre_m = Some(worst.centre_m);
        Ok(self)
    }

    pub fn with_wall_spacing(mut self, first_m: f64) -> Result<Self, SolveError> {
        if self.request.sweep.is_none()
            || !first_m.is_finite()
            || first_m <= 0.
            || first_m >= self.request.maximum_size_m
        {
            return Err(SolveError::InvalidMesh("Wall spacing requires a flow sweep and a positive first spacing below the bulk size".into()));
        }
        self.wall_spacing_m = Some(first_m);
        Ok(self)
    }

    pub(crate) fn with_spacing(mut self, size: f64) -> Result<Self, SolveError> {
        let ratio = size / self.request.maximum_size_m;
        for local in self.request.region_sizes_m.values_mut() {
            *local *= ratio;
        }
        for place in &mut self.request.refined_places {
            place.size_m *= ratio;
        }
        if let Some(edges) = &mut self.request.edges_per_turn {
            let finer = (f64::from(*edges) / ratio).round() as u32;
            *edges = finer.clamp(*EDGES_PER_TURN.start(), *EDGES_PER_TURN.end());
        }
        self.request.maximum_size_m = size;
        self.request.validate()?;
        Ok(self)
    }

    pub(crate) fn refined_at(mut self, place: crate::RefinedPlace) -> Result<Self, SolveError> {
        self.request.refined_places.push(place);
        self.request.validate()?;
        Ok(self)
    }

    pub fn request(&self) -> &MeshRequest {
        &self.request
    }

    pub(crate) fn regions(&self) -> Result<Vec<MeshRegion>, CaseError> {
        let named = |names: &[String], kind| {
            names
                .iter()
                .map(|name| {
                    Ok(MeshRegion {
                        name: RegionName::new("region", name)?,
                        kind,
                    })
                })
                .collect::<Result<Vec<_>, CaseError>>()
        };
        let mut regions = named(&self.boundary_names, RegionKind::Boundary)?;
        regions.extend(named(&self.volume_names, RegionKind::Volume)?);
        Ok(regions)
    }

    pub fn stage(&self) -> Result<StageOperation, SolveError> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut signature = DefaultHasher::new();
        GMSH_IMAGE.hash(&mut signature);
        MESHER.hash(&mut signature);
        self.wall_spacing_m.map(f64::to_bits).hash(&mut signature);
        self.refinement_centre_m
            .map(|p| p.map(f64::to_bits))
            .hash(&mut signature);
        self.source_sha256.hash(&mut signature);
        self.solid_quality
            .map(|pair| pair.map(f64::to_bits))
            .hash(&mut signature);
        self.cell_limit.hash(&mut signature);
        self.aimed_cells.hash(&mut signature);
        self.size_floor_m.map(f64::to_bits).hash(&mut signature);
        serde_json::to_vec(&self.request)
            .map_err(|error| SolveError::InvalidMesh(error.to_string()))?
            .hash(&mut signature);
        Ok(StageOperation::Mesh(PipelineStage {
            outputs: vec![PortType::Mesh],
            cost: CostClass::External,
            content_signature: signature.finish(),
        }))
    }

    fn write(&self, input: &Path) -> Result<(), SolveError> {
        if let Some(region) = self
            .request
            .boundaries
            .iter()
            .find(|region| region.select == BoundarySelector::Region {})
        {
            return Err(SolveError::InvalidMesh(format!(
                "{} is a recorded region, which only a project with a regions entry can find",
                region.name
            )));
        }
        #[derive(Serialize)]
        struct StagedJob<'a> {
            gmsh_version: &'a str,
            occ_version: &'a str,
            geometry: &'a str,
            element_order: u8,
            maximum_size_m: f64,
            region_sizes_m: &'a std::collections::BTreeMap<String, f64>,
            refined_places: &'a [crate::RefinedPlace],
            selection_tolerance_m: f64,
            require_every_boundary: bool,
            boundary_names: &'a [String],
            volume_names: &'a [String],
            boundaries: &'a [BoundarySelection],
            volumes: &'a [VolumeSelection],
            sweep: Option<&'a Sweep>,
            maximum_sweep_layers: u32,
            wall_spacing_m: Option<f64>,
            solid_quality: Option<[f64; 2]>,
            cell_limit: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            aimed_cells: Option<u64>,
            size_floor_m: Option<f64>,
            refinement_centre_m: Option<[f64; 3]>,
            edges_per_turn: Option<u32>,
            joins_bodies: bool,
        }
        let job = StagedJob {
            gmsh_version: REPORTED_GMSH_VERSION,
            occ_version: REPORTED_OCC_VERSION,
            geometry: self.format.staged_name(),
            element_order: self.request.element().order(),
            maximum_size_m: self.request.maximum_size_m,
            region_sizes_m: &self.request.region_sizes_m,
            refined_places: &self.request.refined_places,
            selection_tolerance_m: self.request.selection_tolerance_m,
            require_every_boundary: self.request.solver == Solver::OpenFoam,
            boundary_names: &self.boundary_names,
            volume_names: &self.volume_names,
            boundaries: &self.request.boundaries,
            volumes: &self.request.volumes,
            sweep: self.request.sweep.as_ref(),
            maximum_sweep_layers: MAX_SWEEP_LAYERS,
            wall_spacing_m: self.wall_spacing_m,
            solid_quality: self.solid_quality,
            cell_limit: self.cell_limit,
            aimed_cells: self.aimed_cells,
            size_floor_m: self.size_floor_m,
            refinement_centre_m: self.refinement_centre_m,
            edges_per_turn: self.request.edges_per_turn,
            joins_bodies: self.request.joins_bodies,
        };
        fs::write(input.join(self.format.staged_name()), &self.staged)?;
        fs::write(
            input.join("job.json"),
            serde_json::to_vec(&job).map_err(|error| SolveError::Failed(error.to_string()))?,
        )?;
        Ok(())
    }
}

pub fn requested_geometry(mesh_request: &Path) -> Option<PathBuf> {
    let bytes = read_bounded(mesh_request, MAX_REQUEST_BYTES).ok()?;
    let request: MeshRequest = serde_json::from_slice(&bytes).ok()?;
    Some(parent_directory(mesh_request).join(request.geometry))
}

pub(crate) fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, SolveError> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(SolveError::InvalidMesh(format!(
            "{} exceeds {limit} bytes",
            path.display()
        )));
    }
    Ok(bytes)
}

pub(crate) fn resolve_geometry(geometry: &Path, root: &Path) -> Result<PathBuf, SolveError> {
    if !geometry
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(SolveError::InvalidMesh(
            "geometry must be a path below the request's directory".into(),
        ));
    }
    let root = root.canonicalize()?;
    let resolved = root.join(geometry).canonicalize()?;
    if !resolved.starts_with(&root) || !resolved.is_file() {
        return Err(SolveError::InvalidMesh(
            "geometry must be a file inside the request's directory".into(),
        ));
    }
    Ok(resolved)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum MeshProgress {
    Dimension { dimension: u8 },
    Percent { dimension: u8, percent: u8 },
    Generated { nodes: u64, elements: u64 },
}

#[derive(Default)]
struct ProgressParser {
    dimension: u8,
}

impl ProgressParser {
    fn line(&mut self, line: &str) -> Option<MeshProgress> {
        let message = line.trim_end().strip_prefix("Info    : ")?;
        if let Some(dimension) = message
            .strip_prefix("Meshing ")
            .and_then(|rest| rest.strip_suffix("D..."))
            .and_then(|digit| digit.parse().ok())
            .filter(|dimension| (1..=3).contains(dimension))
        {
            self.dimension = dimension;
            return Some(MeshProgress::Dimension { dimension });
        }
        if let Some(percent) = message
            .strip_prefix('[')
            .and_then(|rest| rest.split_once("%] Meshing "))
            .and_then(|(percent, _)| percent.trim().parse().ok())
            .filter(|percent| *percent <= 100 && self.dimension > 0)
        {
            return Some(MeshProgress::Percent {
                dimension: self.dimension,
                percent,
            });
        }
        let (nodes, elements) = message.strip_suffix(" elements")?.split_once(" nodes ")?;
        Some(MeshProgress::Generated {
            nodes: nodes.parse().ok()?,
            elements: elements.parse().ok()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshProvenance {
    pub mesher: String,
    pub version: String,
    pub geometry_kernel: String,
    pub image: String,
    pub platform: String,
    pub host_os: String,
    pub container_memory_limit_bytes: u64,
    pub staging_limit_bytes: u64,
    pub wall_time_limit_ms: u64,
    pub request: MeshRequest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_spacing_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refinement_centre_m: Option<[f64; 3]>,
    pub geometry_format: GeometryFormat,
    pub geometry_sha256: String,
    pub mesh_sha256: String,
    pub exit_code: i32,
    pub mesher_wall_ms: u64,
    pub connector_wall_ms: u64,
    pub docker_client_peak_bytes: Option<u64>,
    pub container_peak_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshResult {
    pub schema_version: u32,
    pub provenance: MeshProvenance,
    pub quality: MeshQuality,
    pub progress: Vec<MeshProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub straight_edges: Option<StraightEdges>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repaired_cells: Option<RepairedCells>,
    pub log: String,
    pub mesh: VolumeMesh,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StraightEdges {
    pub edges: u64,
    pub largest_move_m: f64,
}

impl StraightEdges {
    fn from_log(log: &str) -> Option<Self> {
        let (edges, largest_move_m) = count_and_move(log, "isogaze_straight_edges ")?;
        Some(Self {
            edges,
            largest_move_m,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairedCells {
    pub changes: u64,
    pub largest_move_m: f64,
}

impl RepairedCells {
    fn from_log(log: &str) -> Option<Self> {
        let (changes, largest_move_m) = count_and_move(log, "isogaze_repaired_cells ")?;
        Some(Self {
            changes,
            largest_move_m,
        })
    }
}

fn count_and_move(log: &str, label: &str) -> Option<(u64, f64)> {
    let (count, largest) = log
        .lines()
        .find_map(|line| line.strip_prefix(label))?
        .split_once(' ')?;
    let count = count.parse().ok()?;
    (count > 0).then_some((count, largest.trim().parse().ok()?))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeshSummary {
    pub status: &'static str,
    pub destination: Option<PathBuf>,
    pub export: Option<PathBuf>,
    pub solver: Solver,
    pub version: String,
    pub image: String,
    pub element: Element,
    pub points: usize,
    pub cells: usize,
    pub regions: Vec<RegionSummary>,
    pub unassigned_faces: usize,
    pub quality: MeshQuality,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub straight_edges: Option<StraightEdges>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repaired_cells: Option<RepairedCells>,
    pub mesher_wall_ms: u64,
    pub connector_wall_ms: u64,
}

impl MeshResult {
    pub fn read(path: &Path) -> Result<Self, SolveError> {
        let result: Self = serde_json::from_slice(&read_bounded(path, DISK_BYTES)?)
            .map_err(|error| SolveError::InvalidMesh(error.to_string()))?;
        if result.schema_version != ARTIFACT_VERSION {
            return Err(SolveError::Unsupported(format!(
                "mesh artifact version {}",
                result.schema_version
            )));
        }
        Ok(result)
    }

    pub fn publish(&self, destination: &Path, token: &CancellationToken) -> Result<(), SolveError> {
        publish_artifact(self, destination, token)
    }

    pub fn export(&self, destination: &Path, walls: &[String]) -> Result<(), SolveError> {
        publish_directory(destination, |files| {
            match self.provenance.request.solver {
                Solver::OpenFoam => write_poly_mesh(&self.mesh, walls, files)?,
                Solver::Calculix | Solver::Elmer | Solver::CodeAster => {
                    write_calculix_mesh(&self.mesh, &files.join("mesh.inp"))?
                }
            }
            if tree_bytes(files)? > EXPORT_BYTES {
                return Err(SolveError::Budget("exported mesh bytes".into()));
            }
            Ok(())
        })
    }

    pub fn summary(&self, destination: Option<PathBuf>, export: Option<PathBuf>) -> MeshSummary {
        MeshSummary {
            status: "meshed",
            destination,
            export,
            solver: self.provenance.request.solver,
            version: self.provenance.version.clone(),
            image: self.provenance.image.clone(),
            element: self.mesh.element(),
            points: self.mesh.points().len(),
            cells: self.mesh.cells().len(),
            regions: self.mesh.regions(),
            unassigned_faces: self.mesh.unassigned_faces().len(),
            quality: self.quality,
            straight_edges: self.straight_edges,
            repaired_cells: self.repaired_cells,
            mesher_wall_ms: self.provenance.mesher_wall_ms,
            connector_wall_ms: self.provenance.connector_wall_ms,
        }
    }
}

impl Docker {
    pub fn discover_gmsh(
        &self,
        cancellation: &CancellationToken,
    ) -> Result<&'static str, SolveError> {
        self.require_image(GMSH_IMAGE, native_platform(), cancellation)?;
        Ok(GMSH_VERSION)
    }

    pub fn mesh(
        &self,
        stage: &StageOperation,
        job: &MeshJob,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
    ) -> Result<MeshResult, SolveError> {
        self.mesh_with_progress(stage, job, staging_root, limits, cancellation, |_| {})
    }

    pub fn mesh_with_progress(
        &self,
        stage: &StageOperation,
        job: &MeshJob,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
        report: impl FnMut(MeshProgress) + Send,
    ) -> Result<MeshResult, SolveError> {
        let started = Instant::now();
        if *stage != job.stage()? {
            return Err(SolveError::InvalidMesh(
                "stage declaration does not match this mesh request".into(),
            ));
        }
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        self.discover_gmsh(cancellation)?;
        let staging = Staging::new(staging_root, "isogaze-mesh-")?;
        job.write(&staging.input())?;
        fs::write(staging.input().join("mesh.py"), MESHER.join("\n"))?;
        let platform = native_platform();
        let mut live = ProgressParser::default();
        let run = self.run_container(
            &ContainerJob {
                image: GMSH_IMAGE,
                version: GMSH_VERSION,
                platform,
                script: SCRIPT,
                staging: &staging,
                runtime: None,
                packages: None,
                started,
                limits,
            },
            cancellation,
            |line| live.line(line),
            report,
        )?;
        if run.exit_code == INVALID_REQUEST_EXIT {
            let reason = run
                .log
                .lines()
                .find_map(|line| line.strip_prefix("*ERROR "))
                .unwrap_or("gmsh refused the request");
            return Err(SolveError::InvalidMesh(reason.into()));
        }
        if run.exit_code != 0 {
            return Err(run.failure(limits));
        }
        let raw = fs::read(staging.work().join("mesh.msh"))?;
        let text = std::str::from_utf8(&raw)
            .map_err(|_| SolveError::Failed("gmsh returned a non-text mesh".into()))?;
        let mesh = msh::read(
            text,
            job.request.element(),
            &job.boundary_names,
            &job.volume_names,
        )?;
        if job.request.solver == Solver::OpenFoam {
            mesh.require_one_body()?;
        }
        let quality = MeshQuality::of(job.request.solver, &mesh)?;
        let mut parser = ProgressParser::default();
        let progress = run
            .log
            .lines()
            .filter_map(|line| parser.line(line))
            .collect();
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let mesher_wall_ms = run.compute_wall_ms()? as u64;
        Ok(MeshResult {
            schema_version: ARTIFACT_VERSION,
            provenance: MeshProvenance {
                mesher: "gmsh".into(),
                version: GMSH_VERSION.into(),
                geometry_kernel: GMSH_KERNEL.into(),
                image: GMSH_IMAGE.into(),
                platform: platform.into(),
                host_os: std::env::consts::OS.into(),
                container_memory_limit_bytes: limits.memory_bytes.get(),
                staging_limit_bytes: limits.disk_bytes.get(),
                wall_time_limit_ms: limits.wall_time.as_millis() as u64,
                request: job.request.clone(),
                wall_spacing_m: job.wall_spacing_m,
                refinement_centre_m: job.refinement_centre_m,
                geometry_format: job.format,
                geometry_sha256: job.source_sha256.clone(),
                mesh_sha256: sha256_bytes(&raw),
                exit_code: run.exit_code,
                mesher_wall_ms,
                connector_wall_ms: (started.elapsed().as_millis() as u64)
                    .saturating_sub(mesher_wall_ms),
                docker_client_peak_bytes: run.docker_client_peak_bytes,
                container_peak_bytes: run.container_peak_bytes,
            },
            quality,
            progress,
            straight_edges: StraightEdges::from_log(&run.log),
            repaired_cells: RepairedCells::from_log(&run.log),
            log: run.log,
            mesh,
        })
    }
}
