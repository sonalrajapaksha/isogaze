use super::NamedFaces;
use crate::{
    Bounds, CaseDocument, Face, FaceId, GeneralCase, GeometryDocument, SolveError, Surface,
    general::{Analysis, ConditionKind, Target},
    geometry::{Vector, dot, norm, subtract},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const PLACE_TOLERANCE_MM: f64 = 0.01;
const PARALLEL: f64 = 1e-6;
const MM: f64 = 1e-3;

#[derive(schemars::JsonSchema, Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    pub case: Value,
    pub interfaces: BTreeMap<String, Vec<Place>>,
    pub support_zone_mm: f64,
}

#[derive(schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub centre_mm: [f64; 3],
    pub direction: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_mm: Option<f64>,
}

impl Place {
    fn is_valid(&self) -> bool {
        self.centre_mm.iter().all(|value| value.is_finite())
            && self.direction.iter().all(|value| value.is_finite())
            && norm(self.direction) > PARALLEL
            && self
                .radius_mm
                .is_none_or(|radius| radius.is_finite() && radius > 0.)
    }

    fn fits(&self, face: &Face) -> bool {
        let centre = self.centre_mm.map(|value| value * MM);
        let length = norm(self.direction);
        let direction = self.direction.map(|value| value / length);
        let tolerance = PLACE_TOLERANCE_MM * MM;
        match (&face.surface, self.radius_mm) {
            (Surface::Plane {}, None) => {
                dot(face.normal, direction) > 1. - PARALLEL
                    && norm(subtract(face.centre_m, centre)) <= tolerance
            }
            (
                Surface::Cylinder {
                    axis,
                    origin_m,
                    radius_m,
                    ..
                },
                Some(radius),
            ) => {
                let arm = subtract(centre, *origin_m);
                let along = dot(arm, *axis);
                let away: Vector = std::array::from_fn(|i| arm[i] - along * axis[i]);
                dot(*axis, direction).abs() > 1. - PARALLEL
                    && (radius_m - radius * MM).abs() <= tolerance
                    && norm(away) <= tolerance
                    && holds(&face.bounds, centre, tolerance)
            }
            _ => false,
        }
    }

    fn describe(&self) -> String {
        let at = shown(self.centre_mm);
        match self.radius_mm {
            Some(radius) => format!("a round face of radius {radius} mm around {at}"),
            None => format!(
                "a flat face with its centre at {at} that faces {}",
                shown(self.direction)
            ),
        }
    }
}

fn holds(bounds: &Bounds, point: Vector, tolerance: f64) -> bool {
    (0..3).all(|axis| {
        (bounds.minimum_m[axis] - tolerance..=bounds.maximum_m[axis] + tolerance)
            .contains(&point[axis])
    })
}

pub(super) fn shown(values: [f64; 3]) -> String {
    let rounded = values.map(|value| (value * 1000.).round() / 1000. + 0.);
    format!("({}, {}, {}) mm", rounded[0], rounded[1], rounded[2])
}

impl Setup {
    pub(super) fn parsed(&self) -> Result<GeneralCase, SolveError> {
        let bytes = self.case.to_string();
        let CaseDocument::General(case) = CaseDocument::parse(bytes.as_bytes())? else {
            return Err(SolveError::Unsupported(
                "a draft needs a version 3 case".into(),
            ));
        };
        let [step] = case.steps() else {
            return Err(SolveError::Unsupported(
                "a draft solves a case with one static step".into(),
            ));
        };
        if !matches!(step.analysis, Analysis::Static { .. }) {
            return Err(SolveError::Unsupported(
                "a draft solves a static case. Other analyses are not connected to the draft yet"
                    .into(),
            ));
        }
        if !(self.support_zone_mm.is_finite() && self.support_zone_mm >= 0.) {
            return Err(SolveError::InvalidCase(
                "support_zone_mm must be zero or larger".into(),
            ));
        }
        let regions = condition_regions(&case);
        for region in &regions {
            let places = self
                .interfaces
                .get(region)
                .filter(|places| !places.is_empty() && places.iter().all(Place::is_valid));
            if places.is_none() {
                return Err(SolveError::InvalidCase(format!(
                    "region {region} carries a load or a support, so interfaces must say where it is: a centre, a direction, and a radius for a hole"
                )));
            }
        }
        if let Some(name) = self
            .interfaces
            .keys()
            .find(|name| !regions.contains(name.as_str()))
        {
            return Err(SolveError::InvalidCase(format!(
                "interface {name} is not used by the case"
            )));
        }
        for body in case.bodies() {
            if case.material_of(body).density_kg_m3.is_none() {
                return Err(SolveError::InvalidCase(format!(
                    "material {} needs density_kg_m3, because a draft reports the mass",
                    body.material
                )));
            }
        }
        Ok(case)
    }

    pub(super) fn find_faces(&self, document: &GeometryDocument) -> Result<NamedFaces, SolveError> {
        let mut taken = BTreeSet::new();
        let mut found = NamedFaces::new();
        for (region, places) in &self.interfaces {
            let mut faces: Vec<FaceId> = Vec::new();
            for place in places {
                let fitting: Vec<_> = document
                    .faces
                    .iter()
                    .filter(|face| place.fits(face))
                    .collect();
                let [face] = fitting[..] else {
                    return Err(SolveError::Geometry(format!(
                        "region {region} is not where its load or support acts. The shape needs {} exactly once, and it has it {} times. A draft cannot move a load or a support, so change the shape",
                        place.describe(),
                        fitting.len()
                    )));
                };
                if !taken.insert(face.id.clone()) {
                    return Err(SolveError::Geometry(format!(
                        "{} is used by two places of the load case",
                        face.id
                    )));
                }
                faces.push(face.id.clone());
            }
            found.insert(region.clone(), faces);
        }
        Ok(found)
    }
}

pub(super) fn condition_regions(case: &GeneralCase) -> BTreeSet<String> {
    case.steps()
        .iter()
        .flat_map(|step| &step.conditions)
        .filter_map(|condition| match &condition.target {
            Target::Region(name) => Some(name.to_string()),
            Target::Body(_) => None,
        })
        .collect()
}

pub(super) fn held_regions(case: &GeneralCase) -> BTreeSet<String> {
    case.steps()
        .iter()
        .flat_map(|step| &step.conditions)
        .filter(|condition| {
            matches!(
                condition.kind,
                ConditionKind::Fixed { .. } | ConditionKind::Displacement { .. }
            )
        })
        .filter_map(|condition| match &condition.target {
            Target::Region(name) => Some(name.to_string()),
            Target::Body(_) => None,
        })
        .collect()
}
