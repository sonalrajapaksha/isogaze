mod analysis;
mod change;
mod document;
mod finish;
mod journal;
mod keep;
mod mesh_check;
mod session;
mod setup;
mod source;

pub use analysis::{Analysed, Judged, MeshCheck, Worst};
pub use change::Change;
pub use document::{BuiltShape, PartDocument, create_project};
pub use journal::{Iteration, record};
pub use mesh_check::{DEFAULT_ACCURACY, MeshDecision};
pub use session::{Draft, DraftBudget, DraftRecord, DraftState, NamedRequirement, Outcome, Start};
pub use setup::{Place, Setup};
use source::{NamedFaces, split_history};

use crate::{
    Docker, FaceOrigins, GeometryJob, GeometryLimits, GeometryResult, SolveError, SolveLimits,
    sketch::Sketch,
};
use isogaze_core::graph::CancellationToken;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(schemars::JsonSchema, Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    pub source: String,
    pub parameters: BTreeMap<String, Parameter>,
    pub features: Vec<Feature>,
    pub regions: BTreeMap<String, String>,
    pub sketch: Option<Sketch>,
}

#[derive(schemars::JsonSchema, Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub unit: String,
    pub min: f64,
    pub max: f64,
    pub value: f64,
}

#[derive(schemars::JsonSchema, Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    pub name: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuiltPart {
    pub geometry: GeometryResult,
    pub regions: NamedFaces,
    pub origins: FaceOrigins,
    pub source_sha256: String,
}

impl Part {
    pub fn is_empty(&self) -> bool {
        self.source.trim().is_empty() && self.features.is_empty() && self.sketch.is_none()
    }

    pub fn build(
        &self,
        docker: &Docker,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
    ) -> Result<BuiltPart, SolveError> {
        let composed = self.compose()?;
        let job = GeometryJob::build(&composed.text, &composed.values, GeometryLimits::default())?;
        let mut geometry = docker
            .geometry(&job, staging_root, limits, cancellation)
            .map_err(|error| match error {
                SolveError::Geometry(message) => SolveError::Geometry(composed.explain(&message)),
                error => error,
            })?;
        let (regions, origins) = split_history(std::mem::take(&mut geometry.regions));
        Ok(BuiltPart {
            source_sha256: isogaze_core::project::sha256_bytes(composed.text.as_bytes()),
            geometry,
            regions,
            origins,
        })
    }
}
