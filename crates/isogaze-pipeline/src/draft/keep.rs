use super::{BuiltPart, Change, Iteration, NamedFaces, Part, Setup, finish::BuiltNames};
use crate::{
    Face, FaceId, FaceOrigins, GeometryDocument, Region, RegionDocument, RegionOutcome, SolveError,
    geometry::{norm, subtract},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

const MM: f64 = 1e3;
const MOVED_MM: f64 = 1e-3;

pub(super) struct Base {
    part: Part,
    geometry: GeometryDocument,
    regions: NamedFaces,
    origins: FaceOrigins,
}

#[derive(Debug, Serialize)]
pub(super) struct Assigned {
    region: String,
    old_faces: Vec<FaceId>,
    new_faces: Vec<FaceId>,
    reason: String,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Kept {
    pub states: BTreeMap<String, &'static str>,
    pub assigned: Vec<Assigned>,
}

impl Base {
    pub(super) fn of(
        directory: &Path,
        iterations: &[Iteration],
        undo: Option<usize>,
    ) -> Result<Option<Self>, SolveError> {
        let last = undo.map_or(iterations.len(), |index| index + 1);
        let Some((index, iteration)) = iterations
            .iter()
            .enumerate()
            .take(last)
            .rev()
            .find(|(_, iteration)| iteration.result.get("error").is_none())
        else {
            return Ok(None);
        };
        let files = directory.join(index.to_string());
        let names: BuiltNames = serde_json::from_slice(&fs::read(files.join("names.json"))?)
            .map_err(std::io::Error::other)?;
        Ok(Some(Self {
            part: iteration.part.clone(),
            geometry: GeometryDocument::read(&files.join("geometry.json"))?,
            regions: names.regions,
            origins: names.origins,
        }))
    }

    fn find(&self, faces: &[FaceId], built: &BuiltPart) -> Result<RegionOutcome, SolveError> {
        let record = RegionDocument::record(
            self.geometry.clone(),
            self.origins.clone(),
            vec![Region {
                name: "region".into(),
                faces: faces.to_vec(),
            }],
        )?;
        let mut report = record.match_with(&built.geometry.document, &built.origins);
        Ok(report.regions.remove(0).outcome)
    }

    pub(super) fn keep(
        &self,
        change: &Change,
        part: &Part,
        built: &BuiltPart,
    ) -> Result<Kept, SolveError> {
        let mut kept = Kept::default();
        let mut refused = Vec::new();
        for (name, new_faces) in &built.regions {
            let Some(old_faces) = self.regions.get(name) else {
                kept.states.insert(name.clone(), "new");
                continue;
            };
            let is_same = part.regions.get(name) == self.part.regions.get(name);
            if change.regions.contains_key(name) || !is_same {
                kept.states.insert(name.clone(), "assigned");
                kept.assigned.push(Assigned {
                    region: name.clone(),
                    old_faces: old_faces.clone(),
                    new_faces: new_faces.clone(),
                    reason: change.reason.trim().into(),
                });
                continue;
            }
            match self.disagreement(old_faces, new_faces, built)? {
                Ok(state) => {
                    kept.states.insert(name.clone(), state);
                }
                Err(why) => refused.push(format!("{name}: {why}")),
            }
        }
        if refused.is_empty() {
            return Ok(kept);
        }
        Err(SolveError::Geometry(format!(
            "these regions may now lie on other faces, so the shape was not solved. {}. If the faces are right, give the same regions again in `regions` of the next change. Otherwise correct their expressions or the shape",
            refused.join(". ")
        )))
    }

    fn disagreement(
        &self,
        old: &[FaceId],
        new: &[FaceId],
        built: &BuiltPart,
    ) -> Result<Result<&'static str, String>, SolveError> {
        let (faces, state) = match self.find(old, built)? {
            RegionOutcome::Kept { faces } => (faces, "kept"),
            RegionOutcome::Split { faces } => (faces, "split"),
            RegionOutcome::Lost { reason } | RegionOutcome::Ambiguous { reason, .. } => {
                return Ok(Err(format!(
                    "its expression gives {}, but {reason}",
                    listed(new, built)
                )));
            }
        };
        let same = faces.iter().collect::<BTreeSet<_>>() == new.iter().collect::<BTreeSet<_>>();
        Ok(if same {
            Ok(state)
        } else {
            Err(format!(
                "its expression gives {}, but the faces of the shape before are now {}",
                listed(new, built),
                listed(&faces, built)
            ))
        })
    }

    pub(super) fn explain(
        &self,
        setup: &Setup,
        built: &BuiltPart,
        error: SolveError,
    ) -> SolveError {
        let SolveError::Geometry(message) = error else {
            return error;
        };
        let Ok(before) = setup.find_faces(&self.geometry) else {
            return SolveError::Geometry(message);
        };
        let found: Vec<String> = before
            .iter()
            .filter(|(name, _)| message.contains(&format!("region {name} ")))
            .filter_map(|(name, faces)| {
                let outcome = self.find(faces, built).ok()?;
                Some(format!("{name} {}", self.fate(faces, &outcome, built)))
            })
            .collect();
        if found.is_empty() {
            return SolveError::Geometry(message);
        }
        SolveError::Geometry(format!(
            "{message}. Compared with the last shape that was built, {}",
            found.join("; ")
        ))
    }

    fn fate(&self, old: &[FaceId], outcome: &RegionOutcome, built: &BuiltPart) -> String {
        let new = match outcome {
            RegionOutcome::Lost { reason } | RegionOutcome::Ambiguous { reason, .. } => {
                return format!("was not found again, because {reason}");
            }
            RegionOutcome::Split { faces } => {
                return format!("was split into {}", listed(faces, built));
            }
            RegionOutcome::Kept { faces } => faces,
        };
        let one = |document: &GeometryDocument, faces: &[FaceId]| -> Option<Face> {
            match faces {
                [face] => document.face(face).cloned(),
                _ => None,
            }
        };
        let (Some(from), Some(to)) = (one(&self.geometry, old), one(&built.geometry.document, new))
        else {
            return format!("is now {}", listed(new, built));
        };
        let moved = subtract(to.centre_m, from.centre_m).map(|value| value * MM);
        let shift = if norm(moved) > MOVED_MM {
            let [x, y, z] = moved;
            format!("moved its centre by ({x:.3}, {y:.3}, {z:.3}) mm")
        } else {
            "kept its centre".into()
        };
        format!(
            "is now {} and {shift}. Its area went from {:.1} to {:.1} mm²",
            listed(new, built),
            from.area_m2 * MM * MM,
            to.area_m2 * MM * MM
        )
    }
}

fn listed(faces: &[FaceId], built: &BuiltPart) -> String {
    if faces.is_empty() {
        return "no face".into();
    }
    faces
        .iter()
        .map(|face| match built.origins.get(face) {
            Some(origin) => format!("{} of {origin}", face.0),
            None => face.0.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}
