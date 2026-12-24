use super::{Feature, Iteration, Parameter, Part};
use crate::{SolveError, sketch::Sketch};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_REASON_CHARACTERS: usize = 4000;

#[derive(schemars::JsonSchema, Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Change {
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<Part>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, Parameter>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<Feature>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub regions: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sketch: Option<Sketch>,
    pub solve: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh_size_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edges_per_turn: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<f64>,
}

fn refused(message: String) -> SolveError {
    SolveError::Draft(message)
}

impl Change {
    pub(super) fn apply(&self, earlier: &[Iteration], start: &Part) -> Result<Part, SolveError> {
        if self.reason.trim().is_empty() || self.reason.chars().count() > MAX_REASON_CHARACTERS {
            return Err(refused(format!(
                "Give a reason for the change, with at most {MAX_REASON_CHARACTERS} characters."
            )));
        }
        let mut part = match (self.undo, &self.part) {
            (Some(_), Some(_)) => {
                return Err(refused(
                    "Choose either a whole part or an earlier iteration, not both.".into(),
                ));
            }
            (Some(index), None) => earlier
                .get(index)
                .ok_or_else(|| refused(format!("The draft has no iteration {index}.")))?
                .part
                .clone(),
            (None, Some(part)) => part.clone(),
            (None, None) => earlier
                .last()
                .map_or(start, |iteration| &iteration.part)
                .clone(),
        };
        for name in &self.remove {
            let count = part.features.len();
            part.features.retain(|feature| feature.name != *name);
            let found = (part.features.len() < count)
                | part.parameters.remove(name).is_some()
                | part.regions.remove(name).is_some()
                | (name == "sketch" && part.sketch.take().is_some());
            if !found {
                return Err(refused(format!(
                    "The part has no feature, parameter or region named {name}."
                )));
            }
        }
        if let Some(source) = &self.source {
            part.source.clone_from(source);
        }
        part.parameters.extend(self.parameters.clone());
        for (name, value) in &self.values {
            part.parameters
                .get_mut(name)
                .ok_or_else(|| refused(format!("The part has no parameter named {name}.")))?
                .value = *value;
        }
        for feature in &self.features {
            match part
                .features
                .iter_mut()
                .find(|existing| existing.name == feature.name)
            {
                Some(existing) => existing.source.clone_from(&feature.source),
                None => part.features.push(feature.clone()),
            }
        }
        part.regions.extend(self.regions.clone());
        if let Some(sketch) = &self.sketch {
            part.sketch = Some(sketch.clone());
        }
        if part.is_empty() {
            return Err(refused(
                "The part is empty. Give it a source, a feature or a sketch.".into(),
            ));
        }
        part.compose()?;
        Ok(part)
    }
}
