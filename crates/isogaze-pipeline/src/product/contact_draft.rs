use super::{ContactView, ProductError};
use crate::{
    BodyPlace, BoundarySelection, BoundarySelector, ContactKind, ContactModel, ContactPair,
    ContactReport, ContactState, FacePlace, VolumeSelection, VolumeSelector,
    cad::{BodyId, BodyKind, FaceId, GeometryDocument, Surface},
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
    pub kind: ContactKind,
    pub distance_m: f64,
    pub overlap_volume_m3: f64,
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
            kind: view.contact.kind,
            distance_m: view.contact.distance_m,
            overlap_volume_m3: view.contact.overlap_volume_m3,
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
            kind: found.kind,
            distance_m: found.distance_m,
            overlap_volume_m3: found.overlap_volume_m3,
            pairs: found.pairs.clone(),
            model: model.unwrap_or(found.proposed),
        })
        .collect()
}

fn body_label(geometry: &GeometryDocument, id: &BodyId) -> String {
    geometry
        .bodies
        .iter()
        .find(|body| body.id == *id)
        .and_then(|body| geometry.parts.iter().find(|part| part.id == body.part))
        .filter(|part| !part.name.is_empty() && part.name != id.0)
        .map_or_else(|| id.to_string(), |part| format!("{id} ({})", part.name))
}

fn overlap_diagnostic(
    geometry: &GeometryDocument,
    contact: &ChosenContact,
    has_meeting_faces: bool,
) -> String {
    let first = body_label(geometry, &contact.first_body);
    let second = body_label(geometry, &contact.second_body);
    let body_volume = |id: &BodyId| {
        geometry
            .bodies
            .iter()
            .find(|body| body.id == *id)?
            .volume_m3
            .filter(|volume| volume.is_finite() && *volume > 0.)
    };
    let smaller_volume = match (
        body_volume(&contact.first_body),
        body_volume(&contact.second_body),
    ) {
        (Some(a), Some(b)) => Some(a.min(b)),
        _ => None,
    };
    let mut measures = Vec::new();
    if contact.overlap_volume_m3.is_finite() && contact.overlap_volume_m3 > 0. {
        let share = smaller_volume
            .map(|smaller| 100. * contact.overlap_volume_m3 / smaller)
            .filter(|share| share.is_finite());
        if let Some(share) = share {
            measures.push(format!(
                "overlap volume {:.3e} m^3 ({share:.1}% of the smaller body)",
                contact.overlap_volume_m3
            ));
        } else {
            measures.push(format!(
                "overlap volume {:.3e} m^3",
                contact.overlap_volume_m3
            ));
        }
    }
    if contact.distance_m.is_finite() && contact.distance_m < 0. {
        measures.push(format!("mean depth {:.3e} m", -contact.distance_m));
    }
    let measured = if measures.is_empty() {
        String::new()
    } else {
        format!(" ({})", measures.join(", "))
    };
    let faces = if has_meeting_faces {
        "even though some faces are within reach, overlapping solids cannot be meshed as separate contacting parts"
    } else {
        "no two faces meet, so no surface can carry contact"
    };
    format!(
        "{}: {} and {} overlap in the CAD{measured}; {faces}. Cut the overlap out of one body in the CAD, then search again",
        contact.name, first, second
    )
}

fn contact_problem(geometry: &GeometryDocument, contact: &ChosenContact) -> Option<String> {
    if contact.first_body == contact.second_body {
        return Some(format!(
            "{}: both sides name {}, so it cannot form a two-body contact",
            contact.name, contact.first_body
        ));
    }
    let [first, second] = contact.faces();
    let has_meeting_faces = !first.is_empty() && !second.is_empty();
    if !contact.overlap_volume_m3.is_finite() || contact.overlap_volume_m3 < 0. {
        return Some(format!(
            "{}: overlap_volume_m3 must be finite and at least 0",
            contact.name
        ));
    }
    if contact.kind == ContactKind::Overlap || contact.overlap_volume_m3 > 0. {
        return Some(overlap_diagnostic(geometry, contact, has_meeting_faces));
    }
    if !has_meeting_faces {
        let first_label = body_label(geometry, &contact.first_body);
        let second_label = body_label(geometry, &contact.second_body);
        let relation = match contact.kind {
            ContactKind::Touching => "touching without a shared face".to_string(),
            ContactKind::Gap if contact.distance_m.is_finite() && contact.distance_m > 0. => {
                format!("separated by {:.3e} m", contact.distance_m)
            }
            ContactKind::Gap => "separated by a gap".to_string(),
            ContactKind::Overlap => unreachable!(),
        };
        return Some(format!(
            "{}: {} and {} have no two faces that meet ({relation}), so no surface can carry contact. Check whether they meet only along an edge or corner, or adjust the CAD geometry and search again",
            contact.name, first_label, second_label
        ));
    }
    for pair in &contact.pairs {
        if !pair.area_m2.is_finite() || pair.area_m2 <= 0. {
            return Some(format!(
                "{}: face pair {} and {} has non-positive contact area, so no surface can carry contact",
                contact.name, pair.first_face, pair.second_face
            ));
        }
        for (face_id, expected_body) in [
            (&pair.first_face, &contact.first_body),
            (&pair.second_face, &contact.second_body),
        ] {
            match geometry.faces.iter().find(|face| face.id == *face_id) {
                None => {
                    return Some(format!("{}: the shape has no face {face_id}", contact.name));
                }
                Some(face) if face.body != *expected_body => {
                    return Some(format!(
                        "{}: face {face_id} belongs to {}, not {expected_body}",
                        contact.name, face.body
                    ));
                }
                Some(_) => {}
            }
        }
    }
    None
}

fn require_solid_bodies(geometry: &GeometryDocument) -> Result<(), ProductError> {
    let mut open_shells = Vec::new();
    let mut invalid_solids = Vec::new();
    for body in &geometry.bodies {
        match (body.kind, body.volume_m3) {
            (BodyKind::Solid, Some(volume)) if volume.is_finite() && volume > 0. => {}
            (BodyKind::Solid, _) => invalid_solids.push(body.id.0.as_str()),
            (BodyKind::OpenShell, _) => open_shells.push(body.id.0.as_str()),
        }
    }
    if !open_shells.is_empty() {
        let detail = match open_shells.as_slice() {
            [only] => format!("{only} is an open shell, so it has no inside. Repair it first"),
            many => format!(
                "{} of {} bodies are open shells ({}), so they have no inside. Repair them first",
                many.len(),
                geometry.bodies.len(),
                many.join(", ")
            ),
        };
        return Err(ProductError::Invalid(detail));
    }
    if !invalid_solids.is_empty() {
        let detail = match invalid_solids.as_slice() {
            [only] => format!(
                "{only} has no positive volume, so it cannot be used as a solid. Repair it first"
            ),
            many => format!(
                "{} bodies have no positive volume ({}), so they cannot be used as solids. Repair them first",
                many.len(),
                many.join(", ")
            ),
        };
        return Err(ProductError::Invalid(detail));
    }
    Ok(())
}

pub fn draft_contacts(
    geometry: &GeometryDocument,
    contacts: &[ChosenContact],
    friction_coefficient: Option<f64>,
) -> Result<ContactDraft, ProductError> {
    if let Some(value) = friction_coefficient
        && !(1e-3..=2.).contains(&value)
    {
        return Err(ProductError::Invalid(
            "friction_coefficient must be between 1e-3 and 2.0 (omit it for frictionless contact)"
                .into(),
        ));
    }
    require_solid_bodies(geometry)?;
    let problems: Vec<String> = contacts
        .iter()
        .filter_map(|contact| contact_problem(geometry, contact))
        .collect();
    if !problems.is_empty() {
        let detail = match problems.as_slice() {
            [only] => only.clone(),
            many => format!(
                "{} contacts cannot be drafted: {}",
                many.len(),
                many.join("; ")
            ),
        };
        return Err(ProductError::Invalid(detail));
    }
    let mut seats = Seats::default();
    let mut interactions = Vec::new();
    for contact in contacts {
        let [first, second] = contact.faces();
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
    use crate::cad::{
        Body, Bounds, Face, GEOMETRY_DOCUMENT_VERSION, GeometrySource, LengthUnit, Part, PartId,
        Placement, SourceFormat,
    };

    fn bounds() -> Bounds {
        Bounds {
            minimum_m: [0.; 3],
            maximum_m: [0.01; 3],
        }
    }

    fn geometry(bodies: Vec<Body>, faces: Vec<Face>, parts: Vec<Part>) -> GeometryDocument {
        GeometryDocument {
            version: GEOMETRY_DOCUMENT_VERSION,
            source: GeometrySource {
                name: "assembly.step".into(),
                sha256: "0".repeat(64),
                shape_sha256: "0".repeat(64),
                format: SourceFormat::Step,
                unit: LengthUnit::Millimetre,
                metres_per_unit: 1e-3,
                unit_stated: true,
                schema: None,
                kernel: "occ".into(),
            },
            parts,
            bodies,
            faces,
            edges: Vec::new(),
            tolerances: Vec::new(),
            findings: Vec::new(),
            changes: Vec::new(),
            not_read: Vec::new(),
        }
    }

    fn part(id: &str, name: &str) -> Part {
        Part {
            id: PartId(id.into()),
            parent: None,
            name: name.into(),
            colour: None,
            placement: Placement {
                rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                translation_m: [0.; 3],
            },
        }
    }

    fn solid(id: &str, part_id: &str, volume_m3: f64) -> Body {
        Body {
            id: BodyId(id.into()),
            part: PartId(part_id.into()),
            kind: BodyKind::Solid,
            volume_m3: Some(volume_m3),
            area_m2: 6e-4,
            centre_m: [0.; 3],
            bounds: bounds(),
            tolerance_m: 1e-7,
        }
    }

    fn face(id: &str, body_id: &str) -> Face {
        Face {
            id: FaceId(id.into()),
            body: BodyId(body_id.into()),
            surface: Surface::Plane {},
            area_m2: 1e-4,
            centre_m: [0.; 3],
            normal: [0., 0., 1.],
            bounds: bounds(),
            colour: None,
            neighbours: Vec::new(),
        }
    }

    fn sample_pair(first: &str, second: &str) -> ContactPair {
        ContactPair {
            first_face: FaceId(first.into()),
            second_face: FaceId(second.into()),
            area_m2: 1e-4,
            area_is_exact: true,
            distance_m: 0.,
        }
    }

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

    #[test]
    fn overlapping_bodies_without_meeting_faces_are_refused_with_volume_and_share() {
        let doc = geometry(
            vec![
                solid("body-1", "part-1", 2e-6),
                solid("body-2", "part-2", 1e-6),
            ],
            Vec::new(),
            vec![part("part-1", "housing"), part("part-2", "pin")],
        );
        let contact = ChosenContact {
            name: "contact-1".into(),
            first_body: BodyId("body-1".into()),
            second_body: BodyId("body-2".into()),
            kind: ContactKind::Overlap,
            distance_m: -2e-3,
            overlap_volume_m3: 5e-7,
            pairs: Vec::new(),
            model: ContactModel::Contact,
        };
        let error = draft_contacts(&doc, &[contact], None)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("body-1 (housing) and body-2 (pin) overlap"),
            "{error}"
        );
        assert!(error.contains("50.0% of the smaller body"), "{error}");
        assert!(error.contains("mean depth 2.000e-3 m"), "{error}");
        assert!(error.contains("no two faces meet"), "{error}");
        assert!(
            error.contains("Cut the overlap out of one body in the CAD"),
            "{error}"
        );
    }

    #[test]
    fn overlapping_bodies_with_meeting_faces_are_also_refused() {
        let doc = geometry(
            vec![
                solid("body-1", "part-1", 1e-6),
                solid("body-2", "part-2", 1e-6),
            ],
            vec![face("face-1", "body-1"), face("face-2", "body-2")],
            vec![part("part-1", "body-1"), part("part-2", "body-2")],
        );
        let contact = ChosenContact {
            name: "contact-1".into(),
            first_body: BodyId("body-1".into()),
            second_body: BodyId("body-2".into()),
            kind: ContactKind::Overlap,
            distance_m: -1e-4,
            overlap_volume_m3: 2e-8,
            pairs: vec![sample_pair("face-1", "face-2")],
            model: ContactModel::Contact,
        };
        let error = draft_contacts(&doc, &[contact], Some(0.15))
            .unwrap_err()
            .to_string();
        assert!(error.contains("overlap in the CAD"), "{error}");
        assert!(
            error.contains("cannot be meshed as separate contacting parts"),
            "{error}"
        );
    }

    #[test]
    fn multiple_overlapping_contacts_are_all_reported() {
        let doc = geometry(
            vec![
                solid("body-1", "part-1", 1e-6),
                solid("body-2", "part-2", 1e-6),
                solid("body-3", "part-3", 1e-6),
            ],
            Vec::new(),
            Vec::new(),
        );
        let contacts = vec![
            ChosenContact {
                name: "contact-1".into(),
                first_body: BodyId("body-1".into()),
                second_body: BodyId("body-2".into()),
                kind: ContactKind::Overlap,
                distance_m: -1e-3,
                overlap_volume_m3: 2e-7,
                pairs: Vec::new(),
                model: ContactModel::Contact,
            },
            ChosenContact {
                name: "contact-2".into(),
                first_body: BodyId("body-2".into()),
                second_body: BodyId("body-3".into()),
                kind: ContactKind::Overlap,
                distance_m: -5e-4,
                overlap_volume_m3: 1e-7,
                pairs: Vec::new(),
                model: ContactModel::Contact,
            },
        ];
        let error = draft_contacts(&doc, &contacts, None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("2 contacts cannot be drafted"), "{error}");
        assert!(error.contains("contact-1"), "{error}");
        assert!(error.contains("contact-2"), "{error}");
    }

    #[test]
    fn non_overlapping_contact_without_faces_is_not_misdiagnosed_as_overlap() {
        let doc = geometry(
            vec![
                solid("body-1", "part-1", 1e-6),
                solid("body-2", "part-2", 1e-6),
            ],
            Vec::new(),
            Vec::new(),
        );
        let contact = ChosenContact {
            name: "contact-1".into(),
            first_body: BodyId("body-1".into()),
            second_body: BodyId("body-2".into()),
            kind: ContactKind::Gap,
            distance_m: 3e-4,
            overlap_volume_m3: 0.,
            pairs: Vec::new(),
            model: ContactModel::Contact,
        };
        let error = draft_contacts(&doc, &[contact], None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("separated by 3.000e-4 m"), "{error}");
        assert!(!error.contains("overlap"), "{error}");
    }

    #[test]
    fn open_shells_are_refused_during_drafting() {
        let open = Body {
            id: BodyId("body-2".into()),
            part: PartId("part-2".into()),
            kind: BodyKind::OpenShell,
            volume_m3: None,
            area_m2: 1e-4,
            centre_m: [0.; 3],
            bounds: bounds(),
            tolerance_m: 1e-7,
        };
        let doc = geometry(
            vec![solid("body-1", "part-1", 1e-6), open],
            Vec::new(),
            Vec::new(),
        );
        let error = draft_contacts(&doc, &[], None).unwrap_err().to_string();
        assert!(error.contains("body-2 is an open shell"), "{error}");
    }

    #[test]
    fn touching_contacts_draft_cleanly() {
        let doc = geometry(
            vec![
                solid("body-1", "part-1", 1e-6),
                solid("body-2", "part-2", 1e-6),
            ],
            vec![face("face-1", "body-1"), face("face-2", "body-2")],
            Vec::new(),
        );
        let contact = ChosenContact {
            name: "contact-1".into(),
            first_body: BodyId("body-1".into()),
            second_body: BodyId("body-2".into()),
            kind: ContactKind::Touching,
            distance_m: 0.,
            overlap_volume_m3: 0.,
            pairs: vec![sample_pair("face-1", "face-2")],
            model: ContactModel::Contact,
        };
        let draft = draft_contacts(&doc, &[contact], Some(0.15)).unwrap();
        assert_eq!(draft.interactions.len(), 1);
        assert_eq!(draft.boundaries.len(), 2);
        assert_eq!(draft.volumes.len(), 2);
    }

    #[test]
    fn invalid_friction_overlap_volume_and_degenerate_solid_are_refused() {
        let doc = geometry(
            vec![
                solid("body-1", "part-1", 1e-6),
                solid("body-2", "part-2", 1e-6),
            ],
            vec![face("face-1", "body-1"), face("face-2", "body-2")],
            Vec::new(),
        );
        let touching = ChosenContact {
            name: "contact-1".into(),
            first_body: BodyId("body-1".into()),
            second_body: BodyId("body-2".into()),
            kind: ContactKind::Touching,
            distance_m: 0.,
            overlap_volume_m3: 0.,
            pairs: vec![sample_pair("face-1", "face-2")],
            model: ContactModel::Contact,
        };
        for invalid in [0., 20., f64::NAN] {
            let error = draft_contacts(&doc, std::slice::from_ref(&touching), Some(invalid))
                .unwrap_err()
                .to_string();
            assert!(error.contains("friction_coefficient"), "{error}");
        }

        let mut bad_overlap = touching;
        bad_overlap.overlap_volume_m3 = f64::NAN;
        let error = draft_contacts(&doc, &[bad_overlap], None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("overlap_volume_m3"), "{error}");
        assert!(!error.contains("Cut the overlap"), "{error}");

        let degenerate = geometry(vec![solid("body-1", "part-1", 0.)], Vec::new(), Vec::new());
        let error = draft_contacts(&degenerate, &[], None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("body-1 has no positive volume"), "{error}");
    }
}
