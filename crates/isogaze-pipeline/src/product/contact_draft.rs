use super::{ContactView, ProductError};
use crate::{
    BodyPlace, BoundarySelection, BoundarySelector, ContactModel, ContactPair, ContactReport,
    ContactState, FacePlace, VolumeSelection, VolumeSelector,
    cad::{BodyId, FaceId, GeometryDocument, Surface},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContactDraft {
    pub interactions: Vec<Value>,
    pub boundaries: Vec<BoundarySelection>,
    pub volumes: Vec<VolumeSelection>,
    pub region_sizes_m: BTreeMap<String, f64>,
}

const ELEMENTS_AROUND_A_SEAT: f64 = 24.;

fn smallest_radius(surface: &Surface) -> Option<f64> {
    match *surface {
        Surface::Cylinder { radius_m, .. } | Surface::Sphere { radius_m, .. } => Some(radius_m),
        Surface::Torus { minor_radius_m, .. } => Some(minor_radius_m),
        Surface::Plane {} | Surface::Cone { .. } | Surface::Freeform { .. } => None,
    }
}

#[derive(Default)]
struct Seats(BTreeMap<BodyId, Vec<BTreeSet<FaceId>>>);

impl Seats {
    fn add(&mut self, body: &BodyId, faces: BTreeSet<FaceId>) {
        let known = self.0.entry(body.clone()).or_default();
        let (touching, mut apart): (Vec<_>, Vec<_>) =
            known.drain(..).partition(|seat| !seat.is_disjoint(&faces));
        apart.push(touching.into_iter().fold(faces, |mut all, seat| {
            all.extend(seat);
            all
        }));
        *known = apart;
    }

    fn name(&self, body: &BodyId, face: &FaceId) -> String {
        let index = self.0[body]
            .iter()
            .position(|seat| seat.contains(face))
            .expect("every face of an accepted contact was added");
        seat_name(body, index)
    }
}

fn seat_name(body: &BodyId, index: usize) -> String {
    format!("{body}-seat-{}", index + 1)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChosenContact {
    pub name: String,
    pub first_body: BodyId,
    pub second_body: BodyId,
    pub pairs: Vec<ContactPair>,
    pub model: ContactModel,
}

impl ChosenContact {
    fn faces(&self) -> [BTreeSet<FaceId>; 2] {
        [
            self.pairs
                .iter()
                .map(|pair| pair.first_face.clone())
                .collect(),
            self.pairs
                .iter()
                .map(|pair| pair.second_face.clone())
                .collect(),
        ]
    }
}

pub fn accepted_contacts(views: &[ContactView]) -> Result<Vec<ChosenContact>, ProductError> {
    let undecided: Vec<_> = views
        .iter()
        .filter(|view| view.state == ContactState::Proposed)
        .map(|view| view.entry.as_str())
        .collect();
    if !undecided.is_empty() {
        return Err(ProductError::Invalid(format!(
            "an engineer has not decided yet on {}. Accept or withdraw them first",
            undecided.join(", ")
        )));
    }
    Ok(views
        .iter()
        .filter(|view| view.state == ContactState::Accepted)
        .map(|view| ChosenContact {
            name: view.entry.clone(),
            first_body: view.contact.first_body.clone(),
            second_body: view.contact.second_body.clone(),
            pairs: view.contact.pairs.clone(),
            model: view.contact.model,
        })
        .collect())
}

pub fn found_contacts(report: &ContactReport, model: Option<ContactModel>) -> Vec<ChosenContact> {
    report
        .contacts
        .iter()
        .enumerate()
        .map(|(index, found)| ChosenContact {
            name: format!("contact-{}", index + 1),
            first_body: found.first_body.clone(),
            second_body: found.second_body.clone(),
            pairs: found.pairs.clone(),
            model: model.unwrap_or(found.proposed),
        })
        .collect()
}

pub fn draft_contacts(
    geometry: &GeometryDocument,
    contacts: &[ChosenContact],
    friction_coefficient: Option<f64>,
) -> Result<ContactDraft, ProductError> {
    let mut seats = Seats::default();
    let mut interactions = Vec::new();
    for contact in contacts {
        let [first, second] = contact.faces();
        if first.is_empty() || second.is_empty() {
            return Err(ProductError::Invalid(format!(
                "{} has no two faces of {} and {} that meet, so no surface can carry it. Often one body is drawn into the other. Cut the overlap out of one body in the CAD, then search again",
                contact.name, contact.first_body, contact.second_body
            )));
        }
        seats.add(&contact.first_body, first);
        seats.add(&contact.second_body, second);
    }
    for contact in contacts {
        let pair = &contact.pairs[0];
        let mut interaction = json!({
            "kind": "contact",
            "name": contact.name,
            "bodies": [contact.first_body, contact.second_body],
            "surfaces": [
                seats.name(&contact.first_body, &pair.first_face),
                seats.name(&contact.second_body, &pair.second_face),
            ],
        });
        match (contact.model, friction_coefficient) {
            (ContactModel::Bonded, _) => interaction["behaviour"] = json!("bonded"),
            (ContactModel::Contact, None) => interaction["behaviour"] = json!("frictionless"),
            (ContactModel::Contact, Some(value)) => {
                interaction["behaviour"] = json!("friction");
                interaction["friction_coefficient"] = json!(value);
            }
        }
        interactions.push(interaction);
    }
    let place = |id: &FaceId, body: Option<BodyPlace>| {
        geometry
            .faces
            .iter()
            .find(|face| face.id == *id)
            .map(|face| FacePlace {
                area_m2: face.area_m2,
                centre_m: face.centre_m,
                body,
            })
            .ok_or_else(|| ProductError::Invalid(format!("the shape has no face {id}")))
    };
    let mut boundaries = Vec::new();
    for (body, known) in &seats.0 {
        let owner = geometry
            .bodies
            .iter()
            .find(|candidate| candidate.id == *body)
            .and_then(|found| {
                Some(BodyPlace {
                    volume_m3: found.volume_m3?,
                    centre_m: found.centre_m,
                })
            });
        for (index, faces) in known.iter().enumerate() {
            boundaries.push(BoundarySelection {
                name: seat_name(body, index),
                select: BoundarySelector::Faces {
                    faces: faces
                        .iter()
                        .map(|id| place(id, owner))
                        .collect::<Result<_, _>>()?,
                },
            });
        }
    }
    let region_sizes_m = seats
        .0
        .iter()
        .flat_map(|(body, known)| {
            known.iter().enumerate().filter_map(|(index, faces)| {
                let radius = geometry
                    .faces
                    .iter()
                    .filter(|face| faces.contains(&face.id))
                    .filter_map(|face| smallest_radius(&face.surface))
                    .reduce(f64::min)?;
                Some((
                    seat_name(body, index),
                    std::f64::consts::TAU * radius / ELEMENTS_AROUND_A_SEAT,
                ))
            })
        })
        .collect();
    let volumes = geometry
        .bodies
        .iter()
        .filter_map(|body| {
            Some(VolumeSelection {
                name: body.id.to_string(),
                select: VolumeSelector::Body {
                    volume_m3: body.volume_m3?,
                    centre_m: body.centre_m,
                },
            })
        })
        .collect();
    Ok(ContactDraft {
        interactions,
        boundaries,
        volumes,
        region_sizes_m,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contacts_that_share_a_face_share_its_surface() {
        let body = BodyId("body-1".into());
        let face = |name: &str| FaceId(name.into());
        let mut seats = Seats::default();
        seats.add(&body, BTreeSet::from([face("a")]));
        seats.add(&body, BTreeSet::from([face("b")]));
        assert_ne!(seats.name(&body, &face("a")), seats.name(&body, &face("b")));
        seats.add(&body, BTreeSet::from([face("b"), face("a")]));
        assert_eq!(seats.name(&body, &face("a")), seats.name(&body, &face("b")));
        assert_eq!(seats.0[&body].len(), 1);
    }
}
