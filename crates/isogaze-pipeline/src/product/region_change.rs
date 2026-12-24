use super::{
    MAX_ENTRIES, ProductContent, ProductError, ProductStore, ProductUpdate, TEXT_CHARACTERS,
    store::new_entry, text,
};
use crate::{FaceId, ProjectRegions, SolveError};
use isogaze_core::sidecar::write_atomic;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegionChange {
    pub regions: BTreeMap<String, Vec<FaceId>>,
    pub shape_sha256: String,
    pub reason: String,
}

fn invalid(error: SolveError) -> ProductError {
    ProductError::Invalid(error.to_string())
}

impl RegionChange {
    fn applied(
        &self,
        found: &ProjectRegions,
        engineer: &str,
    ) -> Result<crate::RegionDocument, ProductError> {
        if found.geometry.source.shape_sha256 != self.shape_sha256 {
            return Err(ProductError::Invalid(
                "the shape changed after these faces were chosen. Choose them again".into(),
            ));
        }
        found
            .record
            .assign(
                found.geometry.clone(),
                found.origins.clone(),
                &self.regions,
                engineer,
                &self.reason,
            )
            .map_err(invalid)
    }

    pub(super) fn apply(&self, project: &Path, engineer: &str) -> Result<(), ProductError> {
        let found = ProjectRegions::of_project(project).map_err(invalid)?;
        let record = serde_json::to_vec_pretty(&self.applied(&found, engineer)?)
            .map_err(|error| ProductError::Damaged(error.to_string()))?;
        write_atomic(&found.record_path, &record)
            .map_err(|error| ProductError::Invalid(format!("the region record: {error}")))
    }
}

impl ProductStore {
    pub fn propose_regions(
        &self,
        regions: BTreeMap<String, Vec<FaceId>>,
        reason: &str,
        proposer: &str,
    ) -> Result<ProductUpdate, ProductError> {
        text("reason", reason, TEXT_CHARACTERS)?;
        let found = ProjectRegions::of_project(self.path()).map_err(invalid)?;
        let change = RegionChange {
            regions,
            shape_sha256: found.geometry.source.shape_sha256.clone(),
            reason: reason.trim().into(),
        };
        change.applied(&found, proposer)?;
        self.update(None, |model| {
            if model.entries.len() >= MAX_ENTRIES {
                return Err(ProductError::Full);
            }
            let entry = new_entry(model, ProductContent::Regions(change), proposer);
            model.entries.push(entry.clone());
            Ok(entry)
        })
    }
}
