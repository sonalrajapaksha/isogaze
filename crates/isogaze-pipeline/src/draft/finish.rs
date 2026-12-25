use super::{
    Draft, DraftState, Iteration, NamedFaces, NamedRequirement, Part, PartDocument, Place, Setup,
    Start, document::BuiltShape,
};
use crate::{
    DesignDocument, EngineDigest, FaceOrigins, GeometryFormat, MeshRequest, Proposal,
    ProposalStore, SolveError, Submitter, engineer_override::alters_display, proposal::Replacement,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

const RATIONALE_CHARACTERS: usize = 1500;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct BuiltNames {
    pub source_sha256: String,
    pub packages: EngineDigest,
    pub regions: NamedFaces,
    pub origins: FaceOrigins,
}

fn refused(message: impl Into<String>) -> SolveError {
    SolveError::Draft(message.into())
}

fn proposal_error(error: crate::ProposalError) -> SolveError {
    match error {
        crate::ProposalError::Design(error) => error,
        error => refused(error.to_string()),
    }
}

#[derive(Debug)]
pub(super) struct ProjectDesign {
    pub has_shape: bool,
    pub part: Part,
    pub case: Option<Value>,
    interfaces: BTreeMap<String, Vec<Place>>,
    support_zone_mm: f64,
}

impl ProjectDesign {
    pub fn setup(&self) -> Option<Setup> {
        self.has_shape.then(|| Setup {
            case: self.case.clone().unwrap_or_else(|| json!({})),
            interfaces: self.interfaces.clone(),
            support_zone_mm: self.support_zone_mm,
        })
    }

    fn is_unchanged_since(&self, start: &Start) -> bool {
        self.has_shape == start.from_design
            && self.part == start.part
            && if self.has_shape {
                self.setup() == start.setup
            } else {
                self.case == start.project_case
            }
    }
}

pub(super) fn obstacle(result: &Value) -> Option<String> {
    if result["solved"] != true {
        return Some("The shape was not solved.".into());
    }
    if let Some([first, ..]) = result["failed_checks"].as_array().map(Vec::as_slice) {
        return Some(format!(
            "A check of the result failed: {}",
            first.as_str().unwrap_or_default()
        ));
    }
    if !result["worst"]["sharp_corner"].is_null() {
        return Some("The highest stress is on or beside a sharp inner corner.".into());
    }
    None
}

pub(super) fn passes(result: &Value) -> bool {
    if obstacle(result).is_some() {
        return false;
    }
    if result["meets_requirements"] == true {
        return true;
    }
    result["mesh"]["check"]["reached"] == false
        && result["requirements"].as_array().is_some_and(|items| {
            !items.is_empty()
                && items
                    .iter()
                    .all(|item| item["margin"].as_f64().is_some_and(|margin| margin >= 0.))
        })
}

fn contradiction(
    iterations: &[Iteration],
    index: usize,
    has_checked_accuracy: bool,
) -> Option<String> {
    let chosen = &iterations[index];
    let mesh = &chosen.result["mesh"];
    iterations.iter().enumerate().find_map(|(other, iteration)| {
        let result = &iteration.result;
        if other == index
            || iteration.solve_ms == 0
            || iteration.part != chosen.part
            || passes(result)
        {
            return None;
        }
        let why = if result["solved"] == true {
            (result["mesh"]["cells"].as_u64() > mesh["cells"].as_u64()).then(|| {
                obstacle(result).unwrap_or_else(|| "It does not meet every requirement.".into())
            })?
        } else {
            let asked = &result["asked"];
            let asked_for_more = asked["accuracy"].is_number()
                || asked["mesh_size_mm"]
                    .as_f64()
                    .zip(mesh["size_mm"].as_f64())
                    .is_some_and(|(asked, used)| asked < used);
            (asked_for_more && !has_checked_accuracy)
                .then(|| result["error"].as_str().unwrap_or_default().to_owned())?
        };
        Some(format!(
            "Iteration {other} solved the same shape on a finer mesh, and that did not work. {why}"
        ))
    })
}

pub(super) fn design_of(project: &Path) -> Result<ProjectDesign, SolveError> {
    let store = ProposalStore::new(project).map_err(proposal_error)?;
    let [geometry, mesh, case] = store.documents().map_err(proposal_error)?;
    let request: MeshRequest =
        serde_json::from_str(&mesh).map_err(|error| SolveError::InvalidMesh(error.to_string()))?;
    if GeometryFormat::of(&request.geometry)? != GeometryFormat::Part {
        return Err(SolveError::Unsupported(
            "a draft changes a part that has a source. The geometry of this project is a CAD file without one".into(),
        ));
    }
    let document = PartDocument::parse(geometry.as_bytes())?;
    let case: Value =
        serde_json::from_str(&case).map_err(|error| SolveError::InvalidCase(error.to_string()))?;
    Ok(ProjectDesign {
        has_shape: document.built.is_some(),
        part: document.part,
        case: Some(case).filter(|case| *case != json!({})),
        interfaces: document.interfaces,
        support_zone_mm: document.support_zone_mm,
    })
}

impl Draft {
    pub fn finish(
        &mut self,
        index: usize,
        rationale: &str,
        submitter: Submitter,
    ) -> Result<Proposal, SolveError> {
        self.require_running()?;
        self.accept_added_requirements()?;
        let start = self.started()?;
        let setup = start
            .setup
            .clone()
            .ok_or_else(|| refused("This draft has no load case yet."))?;
        if !design_of(&self.project)?.is_unchanged_since(start) {
            return Err(refused(
                "The design of the project changed after this draft started. Start a new draft.",
            ));
        }
        let iteration = self
            .iterations
            .get(index)
            .ok_or_else(|| refused(format!("The draft has no iteration {index}.")))?;
        if let Some(why) = obstacle(&iteration.result) {
            return Err(refused(format!(
                "Iteration {index} does not meet every requirement of the project with a solved result, so it cannot become a proposal. {why}"
            )));
        }
        let comparison = super::mesh_check::proof(&self.iterations, index);
        if let Some(why) = contradiction(&self.iterations, index, comparison.is_ok()) {
            return Err(refused(format!(
                "Iteration {index} cannot become a proposal. {why}"
            )));
        }
        if !passes(&iteration.result)
            || iteration.result["requirements"].as_array().map(Vec::len)
                != Some(start.requirements.len())
        {
            return Err(refused(format!(
                "Iteration {index} does not meet every requirement of the project with a solved result, so it cannot become a proposal."
            )));
        }
        let evidence = match start.waiver() {
            Some(review) => format!(
                "MESH CHECK WAIVED by {} on {}. {}",
                review.engineer, review.recorded_at, review.reason
            ),
            None => comparison.map_err(refused)?,
        };
        let rationale = rationale.trim();
        if rationale.is_empty() || rationale.chars().count() > RATIONALE_CHARACTERS {
            return Err(refused(format!(
                "Explain the shape in 1 to {RATIONALE_CHARACTERS} characters."
            )));
        }
        let name = self
            .directory
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let title = format!("Draft {name}, iteration {index}.");
        let store = ProposalStore::new(&self.project).map_err(proposal_error)?;
        let earlier = store
            .list()
            .map_err(proposal_error)?
            .proposals
            .into_iter()
            .find(|proposal| proposal.rationale.starts_with(&format!("Draft {name}, ")));
        let proposal = match earlier {
            Some(proposal)
                if proposal
                    .rationale
                    .starts_with(&format!("{title} {evidence}\n")) =>
            {
                proposal
            }
            Some(_) => {
                return Err(refused(
                    "An existing proposal for this draft has a different iteration or mesh review. Start a new draft.",
                ));
            }
            None => {
                let text = format!(
                    "{title} {evidence}\n{rationale}\n\n{}",
                    summary(&self.record.request, &iteration.result, &start.requirements)
                );
                let files = self.directory.join(index.to_string());
                let mut documents = documents(&files, iteration.part.clone(), &setup)?;
                if start.from_design || start.project_case.is_some() {
                    documents.retain(|document| document.document != DesignDocument::Case);
                }
                store
                    .submit_documents(documents, &text, submitter)
                    .map_err(proposal_error)?
            }
        };
        self.record.state = DraftState::Finished;
        self.record.proposal_id = Some(proposal.id.to_string());
        self.save()?;
        Ok(proposal)
    }
}

fn documents(files: &Path, part: Part, setup: &Setup) -> Result<Vec<Replacement>, SolveError> {
    let names: BuiltNames = serde_json::from_slice(&fs::read(files.join("names.json"))?)
        .map_err(std::io::Error::other)?;
    let step = fs::read_to_string(files.join("shape.step"))?;
    let part = PartDocument::new(
        part,
        setup,
        BuiltShape {
            source_sha256: names.source_sha256,
            packages: names.packages,
            regions: names.regions,
            origins: names.origins,
            step,
        },
    );
    let mut mesh: MeshRequest = serde_json::from_slice(&fs::read(files.join("mesh.json"))?)
        .map_err(|error| SolveError::InvalidMesh(error.to_string()))?;
    mesh.geometry = super::document::GEOMETRY_FILE.into();
    let pretty = |value: &Value| format!("{value:#}\n");
    Ok(vec![
        Replacement {
            document: DesignDocument::Geometry,
            text: part.text()?,
        },
        Replacement {
            document: DesignDocument::Mesh,
            text: pretty(&serde_json::json!(mesh)),
        },
        Replacement {
            document: DesignDocument::Case,
            text: pretty(&setup.case),
        },
    ])
}

fn summary(request: &str, result: &Value, requirements: &[NamedRequirement]) -> String {
    let request: String = request
        .replace("\r\n", "\n")
        .replace('\t', " ")
        .chars()
        .filter(|letter| *letter == '\n' || !alters_display(*letter))
        .take(600)
        .collect();
    let mut text = format!("Request: {request}\n");
    let _ = writeln!(
        text,
        "Mass: {:.4} kg.",
        result["mass"].as_f64().unwrap_or_default()
    );
    for judged in result["requirements"]
        .as_array()
        .into_iter()
        .flatten()
        .take(12)
    {
        let limit = requirements
            .iter()
            .find(|named| judged["id"] == named.id.as_str())
            .map_or("", |named| match named.requirement.limit {
                crate::Limit::AtMost(_) => "at most",
                crate::Limit::AtLeast(_) => "at least",
            });
        let _ = writeln!(
            text,
            "{}: {} is {:.4e} {}, allowed {limit} {:.4e} after the safety factor, margin {:.1}%.",
            judged["id"].as_str().unwrap_or_default(),
            judged["quantity"].as_str().unwrap_or_default(),
            judged["value"].as_f64().unwrap_or_default(),
            judged["unit"].as_str().unwrap_or_default(),
            judged["allowed"].as_f64().unwrap_or_default(),
            100. * judged["margin"].as_f64().unwrap_or_default(),
        );
    }
    let check = &result["mesh"]["check"];
    if let Some(changes) = check["comparison"]["change"].as_object() {
        for (name, delta) in changes {
            let estimate = check["comparison"]["remaining_error"][name]
                .as_f64()
                .map_or_else(|| "unavailable".into(), |x| format!("{:.3}%", 100. * x));
            let _ = writeln!(
                text,
                "{name} changed by {:.3}%, estimated remaining error {estimate}.",
                100. * delta.as_f64().unwrap_or_default()
            );
        }
        let _ = writeln!(text, "{}", check["reason"].as_str().unwrap_or_default());
    }
    if let Some(why) = result["worst"]["why"].as_str() {
        text.push_str(why);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_with_tabs_and_windows_lines_fits_into_a_rationale() {
        let text = summary("Hold\t50 kg\r\non four \u{202e}bolts", &json!({}), &[]);
        assert!(
            !text
                .chars()
                .any(|letter| letter != '\n' && alters_display(letter)),
            "{text:?}"
        );
        assert!(text.contains("Hold 50 kg") && text.contains("on four"));
    }
}
