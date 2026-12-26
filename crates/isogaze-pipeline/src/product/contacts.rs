use super::{
    MAX_ENTRIES, ProductContent, ProductEntry, ProductError, ProductModel, ProductStore,
    ProductUpdate, TEXT_CHARACTERS, store::new_entry, text,
};
use crate::{
    CaseDocument, ContactKind, ContactModel, ContactPair, ContactReport, ContactState, SolveError,
    cad::{BodyId, GeometryDocument},
};
use isogaze_core::project::PreviewProject;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssemblyContact {
    pub first_body: BodyId,
    pub second_body: BodyId,
    pub first_name: String,
    pub second_name: String,
    pub kind: ContactKind,
    pub model: ContactModel,
    pub area_m2: f64,
    pub area_is_exact: bool,
    pub distance_m: f64,
    pub overlap_volume_m3: f64,
    pub pairs: Vec<ContactPair>,
    pub shape_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContactChoice {
    pub first_body: BodyId,
    pub second_body: BodyId,
    pub model: ContactModel,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContactView {
    pub entry: String,
    pub state: ContactState,
    pub contact: AssemblyContact,
}

impl AssemblyContact {
    fn joins(&self, first: &BodyId, second: &BodyId) -> bool {
        (&self.first_body == first && &self.second_body == second)
            || (&self.first_body == second && &self.second_body == first)
    }

    fn describe(&self) -> String {
        format!("{} and {}", self.first_name, self.second_name)
    }
}

fn contacts_of(model: &ProductModel) -> impl Iterator<Item = (&ProductEntry, &AssemblyContact)> {
    model
        .entries
        .iter()
        .filter_map(|entry| match &entry.content {
            ProductContent::Contact(contact) => Some((entry, &**contact)),
            _ => None,
        })
}

fn state_of(entry: &ProductEntry, contact: &AssemblyContact, shape_sha256: &str) -> ContactState {
    if entry.withdrawn.is_some() {
        ContactState::Refused
    } else if contact.shape_sha256 != shape_sha256 {
        ContactState::OutOfDate
    } else if entry.confirmed.is_some() {
        ContactState::Accepted
    } else {
        ContactState::Proposed
    }
}

pub fn contact_views(model: &ProductModel, shape_sha256: &str) -> Vec<ContactView> {
    contacts_of(model)
        .map(|(entry, contact)| ContactView {
            entry: entry.id.clone(),
            state: state_of(entry, contact, shape_sha256),
            contact: contact.clone(),
        })
        .collect()
}

impl ProductStore {
    pub fn propose_contacts(
        &self,
        report: &ContactReport,
        geometry: &GeometryDocument,
        choices: &[ContactChoice],
        proposer: &str,
    ) -> Result<Vec<ProductUpdate>, ProductError> {
        if report.source_sha256 != geometry.source.shape_sha256 {
            return Err(ProductError::Invalid(
                "the contacts were found on another shape".into(),
            ));
        }
        for choice in choices {
            text("reason", &choice.reason, TEXT_CHARACTERS)?;
            if !report.contacts.iter().any(|found| {
                found.first_body == choice.first_body && found.second_body == choice.second_body
                    || found.first_body == choice.second_body
                        && found.second_body == choice.first_body
            }) {
                return Err(ProductError::Invalid(format!(
                    "no contact was found between {} and {}",
                    choice.first_body, choice.second_body
                )));
            }
        }
        let name = |id: &BodyId| {
            geometry
                .bodies
                .iter()
                .find(|body| body.id == *id)
                .and_then(|body| geometry.parts.iter().find(|part| part.id == body.part))
                .map_or_else(|| id.to_string(), |part| part.name.clone())
        };
        let mut updates = Vec::new();
        for found in &report.contacts {
            let known = self.read()?;
            let choice = choices.iter().find(|choice| {
                (&choice.first_body, &choice.second_body) == (&found.first_body, &found.second_body)
                    || (&choice.second_body, &choice.first_body)
                        == (&found.first_body, &found.second_body)
            });
            let is_known = contacts_of(&known).any(|(entry, contact)| {
                (entry.withdrawn.is_none() || choice.is_none())
                    && contact.shape_sha256 == report.source_sha256
                    && contact.joins(&found.first_body, &found.second_body)
            });
            if is_known {
                continue;
            }
            let contact = AssemblyContact {
                first_name: name(&found.first_body),
                second_name: name(&found.second_body),
                first_body: found.first_body.clone(),
                second_body: found.second_body.clone(),
                kind: found.kind,
                model: choice.map_or(found.proposed, |choice| choice.model),
                area_m2: found.area_m2,
                area_is_exact: found.area_is_exact,
                distance_m: found.distance_m,
                overlap_volume_m3: found.overlap_volume_m3,
                pairs: found.pairs.clone(),
                shape_sha256: report.source_sha256.clone(),
                reason: choice.map(|choice| choice.reason.trim().into()),
            };
            updates.push(self.update(None, |model| {
                if model.entries.len() >= MAX_ENTRIES {
                    return Err(ProductError::Full);
                }
                let entry = new_entry(model, ProductContent::Contact(Box::new(contact)), proposer);
                model.entries.push(entry.clone());
                Ok(entry)
            })?);
        }
        Ok(updates)
    }
}

pub fn require_solvable_contacts(
    project: &PreviewProject,
    shape_sha256: &str,
    case: &CaseDocument,
    mesh_joins_bodies: bool,
) -> Result<(), SolveError> {
    let model = ProductModel::of_project(project)
        .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
    let accepted = contacts_of(&model)
        .filter(|(entry, _)| entry.is_confirmed())
        .collect::<Vec<_>>();
    for (entry, contact) in accepted {
        if contact.shape_sha256 != shape_sha256 {
            return Err(SolveError::Unsupported(format!(
                "a solve with the accepted contact {} between {}, because the shape changed after it was accepted. Find the contacts again, then withdraw {}",
                entry.id,
                contact.describe(),
                entry.id
            )));
        }
        let refused =
            |detail: &str| format!("{} accepts {} as {detail}", entry.id, contact.describe());
        match (contact.model, treatment(case, contact)) {
            (ContactModel::Contact, Some(Treatment::Sliding))
            | (ContactModel::Bonded, Some(Treatment::Tied)) => {}
            (ContactModel::Bonded, Some(Treatment::Joined)) if mesh_joins_bodies => {}
            (ContactModel::Contact, _) => {
                return Err(SolveError::InvalidCase(refused(
                    "parts that can slide or separate, but the case has no frictionless or friction contact that names both bodies. Add it to the case",
                )));
            }
            (ContactModel::Bonded, Some(Treatment::Joined)) => {
                return Err(SolveError::InvalidMesh(refused(
                    "bonded, but the mesh request does not join the bodies. Set `joins_bodies` to true, so that they share their cells at the common face, or use a contact with the behaviour bonded, which joins separate meshes",
                )));
            }
            (ContactModel::Bonded, _) => {
                return Err(SolveError::InvalidCase(refused(
                    "bonded, but the case has no bonded interaction that names both bodies. Add it to the case",
                )));
            }
        }
        if contact.kind == ContactKind::Overlap || contact.overlap_volume_m3 > 0. {
            let volume = if contact.overlap_volume_m3.is_finite() && contact.overlap_volume_m3 > 0.
            {
                format!(" ({:.3e} m^3)", contact.overlap_volume_m3)
            } else {
                String::new()
            };
            if contact.pairs.is_empty() {
                return Err(SolveError::InvalidCase(format!(
                    "{} between {} is an overlap{volume} with no meeting faces, so no surface can carry it. Cut the overlap out of one body in the CAD, then search again",
                    entry.id,
                    contact.describe()
                )));
            }
            if contact.model == ContactModel::Bonded {
                return Err(SolveError::InvalidCase(format!(
                    "{} between {} overlaps in the CAD{volume}, so it cannot be solved as bonded. Cut the overlap out of one body in the CAD, then search again",
                    entry.id,
                    contact.describe()
                )));
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Treatment {
    Joined,
    Tied,
    Sliding,
}

fn treatment(case: &CaseDocument, contact: &AssemblyContact) -> Option<Treatment> {
    let CaseDocument::General(case) = case else {
        return None;
    };
    let fits = |body: &str, name: &str, id: &BodyId| body == name || body == id.0;
    case.interactions().iter().find_map(|interaction| {
        let treatment = match interaction {
            crate::general::Interaction::Bonded { .. } => Treatment::Joined,
            crate::general::Interaction::Contact(known) if known.is_bonded() => Treatment::Tied,
            crate::general::Interaction::Contact(_) => Treatment::Sliding,
            _ => return None,
        };
        let has = |name: &str, id: &BodyId| {
            interaction
                .bodies()
                .iter()
                .any(|body| fits(&body.to_string(), name, id))
        };
        (has(&contact.first_name, &contact.first_body)
            && has(&contact.second_name, &contact.second_body))
        .then_some(treatment)
    })
}
