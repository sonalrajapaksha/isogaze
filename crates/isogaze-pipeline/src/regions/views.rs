use super::{
    ContactSearch, FaceOrigins, FluidRefusal, FluidRequest, FluidVolume, Leak, Opening,
    RegionDocument, RegionInputs, RegionOutcome, read_origins,
};
use crate::{
    Docker, FaceId, GEOMETRY_GRANT, GeometryDocument, GeometryJob, GeometryLimits, MeshJob,
    PipelineDocument, ProductStore, ProductUpdate, SolveError, SolveLimits, WallTime,
    gmsh::{GeometryFormat, read_bounded},
    parent_directory,
    pipeline::resolve,
    product::{
        ContactChoice, ContactDraft, ContactView, accepted_contacts, contact_views, draft_contacts,
    },
};
use isogaze_core::{
    graph::CancellationToken,
    project::{PreviewProject, sha256_bytes},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

const SHAPE_FILE: &str = "shape.step";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RegionState {
    Kept,
    Split,
    Lost,
    Ambiguous,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegionView {
    pub name: String,
    pub state: RegionState,
    pub faces: Vec<FaceId>,
    pub candidates: Vec<FaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum FluidState {
    Closed {
        volume: Box<FluidVolume>,
    },
    Leaks {
        openings: Vec<String>,
        leaks: Vec<Leak>,
        is_complete: bool,
    },
    Separate {
        volumes: Vec<Vec<String>>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FluidView {
    pub openings: Vec<Opening>,
    pub result: FluidState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignShape {
    pub step: Vec<u8>,
    pub sha256: String,
}

impl From<super::RegionMatch> for RegionView {
    fn from(found: super::RegionMatch) -> Self {
        let (state, faces, candidates, reason) = match found.outcome {
            RegionOutcome::Kept { faces } => (RegionState::Kept, faces, Vec::new(), None),
            RegionOutcome::Split { faces } => (RegionState::Split, faces, Vec::new(), None),
            RegionOutcome::Lost { reason } => {
                (RegionState::Lost, Vec::new(), Vec::new(), Some(reason))
            }
            RegionOutcome::Ambiguous { reason, candidates } => {
                (RegionState::Ambiguous, Vec::new(), candidates, Some(reason))
            }
        };
        Self {
            name: found.name,
            state,
            faces,
            candidates,
            reason,
        }
    }
}

fn pipeline_of(project: &Path) -> Result<PipelineDocument, SolveError> {
    let raw = fs::read_to_string(project)?;
    let project = PreviewProject::from_json(&raw)
        .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
    PipelineDocument::of_project(&project)?
        .ok_or_else(|| SolveError::InvalidCase("the project has no design to look at".into()))
}

impl DesignShape {
    pub fn of_project(project: &Path) -> Result<Self, SolveError> {
        Self::of_pipeline(&pipeline_of(project)?, parent_directory(project))
    }

    pub fn of_pipeline(document: &PipelineDocument, directory: &Path) -> Result<Self, SolveError> {
        let mesh = resolve(&document.mesh, directory)?;
        let name = MeshJob::read(&mesh)?.request().geometry.clone();
        Self::read(&parent_directory(&mesh).join(name))
    }

    pub fn read(path: &Path) -> Result<Self, SolveError> {
        let format = GeometryFormat::of(path)?;
        Self::of_bytes(path, read_bounded(path, format.byte_limit())?)
    }

    pub(crate) fn of_bytes(path: &Path, bytes: Vec<u8>) -> Result<Self, SolveError> {
        let step = match GeometryFormat::of(path)? {
            GeometryFormat::Step => bytes,
            GeometryFormat::Part => crate::draft::PartDocument::step(&bytes)?,
            _ => {
                return Err(SolveError::Unsupported(
                    "regions, contacts and fluid volumes of a geometry that is not a STEP file or a part".into(),
                ));
            }
        };
        Ok(Self {
            sha256: sha256_bytes(&step),
            step,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRegions {
    pub record: RegionDocument,
    pub record_path: PathBuf,
    pub geometry: GeometryDocument,
    pub origins: FaceOrigins,
}

impl ProjectRegions {
    pub fn of_project(project: &Path) -> Result<Self, SolveError> {
        Self::find(project)?.ok_or_else(|| {
            SolveError::Unsupported(
                "named regions of this project, because its pipeline has no region record. An engineer makes one with `isogaze regions record`".into(),
            )
        })
    }

    fn find(project: &Path) -> Result<Option<Self>, SolveError> {
        let directory = parent_directory(project);
        let Some(RegionInputs {
            record,
            geometry,
            origins,
        }) = pipeline_of(project)?.regions
        else {
            return Ok(None);
        };
        let record_path = resolve(&record, directory)?;
        Ok(Some(Self {
            record: RegionDocument::read(&record_path)?,
            record_path,
            geometry: GeometryDocument::read(&resolve(&geometry, directory)?)?,
            origins: origins
                .map(|path| read_origins(&resolve(&path, directory)?))
                .transpose()?
                .unwrap_or_default(),
        }))
    }

    pub fn views(&self) -> Vec<RegionView> {
        self.record
            .match_with(&self.geometry, &self.origins)
            .regions
            .into_iter()
            .map(RegionView::from)
            .collect()
    }
}

pub fn region_views(project: &Path) -> Result<Vec<RegionView>, SolveError> {
    Ok(ProjectRegions::find(project)?.map_or_else(Vec::new, |found| found.views()))
}

pub fn contact_states(project: &Path) -> Result<Vec<ContactView>, SolveError> {
    let model = ProductStore::new(project)
        .read()
        .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
    Ok(contact_views(
        &model,
        &DesignShape::of_project(project)?.sha256,
    ))
}

impl Docker {
    pub fn describe_design(
        &self,
        project: &Path,
        staging_root: &Path,
        token: &CancellationToken,
    ) -> Result<(DesignShape, GeometryDocument), SolveError> {
        let shape = DesignShape::of_project(project)?;
        let staging = tempfile::tempdir_in(staging_root)?;
        let path = staging.path().join(SHAPE_FILE);
        fs::write(&path, &shape.step)?;
        let read = self.geometry(
            &GeometryJob::read(&path, GeometryLimits::default())?,
            staging.path(),
            GEOMETRY_GRANT.limits(WallTime::DEFAULT),
            token,
        )?;
        Ok((shape, read.document))
    }

    pub fn propose_contacts(
        &self,
        project: &Path,
        search: ContactSearch,
        choices: &[ContactChoice],
        proposer: &str,
        limits: SolveLimits,
        token: &CancellationToken,
    ) -> Result<Vec<ProductUpdate>, SolveError> {
        let staging = tempfile::tempdir_in(parent_directory(project))?;
        let (shape, geometry) = self.describe_design(project, staging.path(), token)?;
        let path = staging.path().join(SHAPE_FILE);
        fs::write(&path, &shape.step)?;
        let report = self.find_contacts(&path, &geometry, search, staging.path(), limits, token)?;
        ProductStore::new(project)
            .propose_contacts(&report, &geometry, choices, proposer)
            .map_err(|error| SolveError::InvalidCase(error.to_string()))
    }

    pub fn draft_contacts(
        &self,
        project: &Path,
        friction_coefficient: Option<f64>,
        token: &CancellationToken,
    ) -> Result<ContactDraft, SolveError> {
        let staging = tempfile::tempdir_in(parent_directory(project))?;
        let (_, geometry) = self.describe_design(project, staging.path(), token)?;
        accepted_contacts(&contact_states(project)?)
            .and_then(|accepted| draft_contacts(&geometry, &accepted, friction_coefficient))
            .map_err(|error| SolveError::InvalidCase(error.to_string()))
    }

    pub fn fluid_view(
        &self,
        project: &Path,
        request: &FluidRequest,
        destination: &Path,
        limits: SolveLimits,
        token: &CancellationToken,
    ) -> Result<FluidView, SolveError> {
        let staging = tempfile::tempdir_in(parent_directory(project))?;
        let (shape, geometry) = self.describe_design(project, staging.path(), token)?;
        let path = staging.path().join(SHAPE_FILE);
        fs::write(&path, &shape.step)?;
        let result = match self.extract_fluid(
            &path,
            &geometry,
            request,
            destination,
            staging.path(),
            limits,
            token,
        ) {
            Ok(volume) => FluidState::Closed {
                volume: Box::new(volume),
            },
            Err(SolveError::Fluid(FluidRefusal::Leak {
                openings,
                leaks,
                is_complete,
            })) => FluidState::Leaks {
                openings,
                leaks,
                is_complete,
            },
            Err(SolveError::Fluid(FluidRefusal::Separate(volumes))) => {
                FluidState::Separate { volumes }
            }
            Err(error) => return Err(error),
        };
        Ok(FluidView {
            openings: request.openings.clone(),
            result,
        })
    }
}
