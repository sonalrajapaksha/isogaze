use super::*;
use crate::{
    CaseError,
    case::{
        document::region,
        reader::{Fields, Value},
    },
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Contact {
    pub name: RegionName,
    pub bodies: Vec<RegionName>,
    pub surfaces: Vec<RegionName>,
    #[serde(flatten)]
    pub behaviour: ContactBehaviour,
    #[serde(skip_serializing_if = "Sliding::is_small")]
    pub sliding: Sliding,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clearance_m: Option<f64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub may_stay_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "behaviour", rename_all = "snake_case")]
pub enum ContactBehaviour {
    Bonded,
    Frictionless,
    Friction { friction_coefficient: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sliding {
    Small,
    Large,
}

impl Sliding {
    fn is_small(&self) -> bool {
        *self == Self::Small
    }
}

impl Contact {
    pub fn is_self_contact(&self) -> bool {
        self.surfaces.len() == 1
    }

    pub fn is_bonded(&self) -> bool {
        self.behaviour == ContactBehaviour::Bonded
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bolt {
    pub name: RegionName,
    pub bodies: Vec<RegionName>,
    #[serde(flatten)]
    pub model: BoltModel,
    pub preload_n: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "model", rename_all = "snake_case")]
pub enum BoltModel {
    Detailed,
    Simple {
        surfaces: Vec<RegionName>,
        material: RegionName,
        stress_area_m2: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Joint {
    pub name: RegionName,
    pub bodies: Vec<RegionName>,
    pub surfaces: Vec<RegionName>,
    #[serde(flatten)]
    pub motion: JointMotion,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "joint", rename_all = "snake_case")]
pub enum JointMotion {
    RigidLink,
    Hinge { point_m: [f64; 3], axis: [f64; 3] },
    Slider { axis: [f64; 3] },
}

impl Interaction {
    pub fn name(&self) -> Option<&RegionName> {
        match self {
            Self::Bonded { .. } => None,
            Self::Contact(contact) => Some(&contact.name),
            Self::Bolt(bolt) => Some(&bolt.name),
            Self::Joint(joint) => Some(&joint.name),
        }
    }

    pub fn bodies(&self) -> &[RegionName] {
        match self {
            Self::Bonded { bodies } => bodies,
            Self::Contact(contact) => &contact.bodies,
            Self::Bolt(bolt) => &bolt.bodies,
            Self::Joint(joint) => &joint.bodies,
        }
    }

    pub fn surfaces(&self) -> &[RegionName] {
        match self {
            Self::Bonded { .. } => &[],
            Self::Contact(contact) => &contact.surfaces,
            Self::Joint(joint) => &joint.surfaces,
            Self::Bolt(bolt) => match &bolt.model {
                BoltModel::Detailed => &[],
                BoltModel::Simple { surfaces, .. } => surfaces,
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum InteractionName {
    Bonded,
    Contact,
    Bolt,
    Joint,
}

pub(super) const INTERACTIONS: [(&str, InteractionName); 4] = [
    ("bonded", InteractionName::Bonded),
    ("contact", InteractionName::Contact),
    ("bolt", InteractionName::Bolt),
    ("joint", InteractionName::Joint),
];

fn names(
    fields: &mut Fields,
    name: &'static str,
    count: std::ops::RangeInclusive<usize>,
    expected: &'static str,
) -> Result<Vec<RegionName>, CaseError> {
    let value = fields.required(name)?;
    let field = value.path().to_owned();
    let found = value
        .list()?
        .into_iter()
        .map(region)
        .collect::<Result<Vec<_>, _>>()?;
    let is_distinct = found.first() != found.get(1);
    if !count.contains(&found.len()) || !is_distinct {
        return Err(CaseError::WrongType { field, expected });
    }
    Ok(found)
}

fn pair(fields: &mut Fields, name: &'static str) -> Result<Vec<RegionName>, CaseError> {
    names(fields, name, 2..=2, "a list of two different names")
}

pub(super) fn contact(fields: &mut Fields) -> Result<Interaction, CaseError> {
    #[derive(Clone, Copy)]
    enum Name {
        Bonded,
        Frictionless,
        Friction,
    }
    let one_or_two = "two different names, or one name for a surface that touches itself";
    let name = region(fields.required("name")?)?;
    let bodies = names(fields, "bodies", 1..=2, one_or_two)?;
    let surfaces = names(fields, "surfaces", 1..=2, one_or_two)?;
    let behaviour = match fields.required("behaviour")?.choice(&[
        ("bonded", Name::Bonded),
        ("frictionless", Name::Frictionless),
        ("friction", Name::Friction),
    ])? {
        Name::Bonded => ContactBehaviour::Bonded,
        Name::Frictionless => ContactBehaviour::Frictionless,
        Name::Friction => ContactBehaviour::Friction {
            friction_coefficient: fields.required("friction_coefficient")?.within(1e-3, 2.)?,
        },
    };
    let sliding = fields
        .optional("sliding")
        .map(|value| value.choice(&[("small", Sliding::Small), ("large", Sliding::Large)]))
        .transpose()?
        .unwrap_or(Sliding::Small);
    let contact = Contact {
        name,
        bodies,
        surfaces,
        behaviour,
        sliding,
        clearance_m: fields
            .optional("clearance_m")
            .map(|value| value.within(-1., 1.))
            .transpose()?,
        may_stay_open: fields
            .optional("may_stay_open")
            .map(Value::flag)
            .transpose()?
            .unwrap_or(false),
    };
    let invalid = |detail: &str| CaseError::InvalidStep {
        step: format!("contact {}", contact.name),
        detail: detail.into(),
    };
    if contact.is_bonded()
        && (contact.is_self_contact()
            || contact.sliding == Sliding::Large
            || contact.may_stay_open
            || contact.clearance_m.is_some())
    {
        return Err(invalid(
            "a bonded contact joins two surfaces for good, so it has no sliding, no clearance_m and no may_stay_open",
        ));
    }
    if contact.is_self_contact() && contact.bodies.len() != 1 {
        return Err(invalid("a surface that touches itself belongs to one body"));
    }
    if contact.bodies.len() != contact.surfaces.len() {
        return Err(invalid(
            "contact between two surfaces needs two bodies, or name both sides of a self-contact gap as one surface on one body",
        ));
    }
    if contact.is_self_contact() && contact.clearance_m.is_some() {
        return Err(invalid(
            "the clearance of a surface to itself follows from its shape",
        ));
    }
    Ok(Interaction::Contact(contact))
}

pub(super) fn bolt(fields: &mut Fields) -> Result<Interaction, CaseError> {
    #[derive(Clone, Copy)]
    enum Name {
        Detailed,
        Simple,
    }
    let name = region(fields.required("name")?)?;
    let bodies = pair(fields, "bodies")?;
    let model = match fields
        .required("model")?
        .choice(&[("detailed", Name::Detailed), ("simple", Name::Simple)])?
    {
        Name::Detailed => BoltModel::Detailed,
        Name::Simple => BoltModel::Simple {
            surfaces: pair(fields, "surfaces")?,
            material: region(fields.required("material")?)?,
            stress_area_m2: fields.required("stress_area_m2")?.within(1e-9, 1.)?,
        },
    };
    Ok(Interaction::Bolt(Bolt {
        name,
        bodies,
        model,
        preload_n: fields.required("preload_n")?.within(1e-3, 1e9)?,
    }))
}

pub(super) fn joint(
    fields: &mut Fields,
    vector: fn(Value, f64) -> Result<[f64; 3], CaseError>,
    direction: fn(Value, f64) -> Result<[f64; 3], CaseError>,
) -> Result<Interaction, CaseError> {
    #[derive(Clone, Copy)]
    enum Name {
        RigidLink,
        Hinge,
        Slider,
    }
    Ok(Interaction::Joint(Joint {
        name: region(fields.required("name")?)?,
        bodies: pair(fields, "bodies")?,
        surfaces: pair(fields, "surfaces")?,
        motion: match fields.required("joint")?.choice(&[
            ("rigid_link", Name::RigidLink),
            ("hinge", Name::Hinge),
            ("slider", Name::Slider),
        ])? {
            Name::RigidLink => JointMotion::RigidLink,
            Name::Hinge => JointMotion::Hinge {
                point_m: vector(fields.required("point_m")?, 1e6)?,
                axis: direction(fields.required("axis")?, 1e6)?,
            },
            Name::Slider => JointMotion::Slider {
                axis: direction(fields.required("axis")?, 1e6)?,
            },
        },
    }))
}

impl GeneralCase {
    pub fn contacts(&self) -> impl Iterator<Item = &Contact> {
        self.interactions
            .iter()
            .filter_map(|interaction| match interaction {
                Interaction::Contact(contact) => Some(contact),
                _ => None,
            })
    }

    pub fn bolts(&self) -> impl Iterator<Item = &Bolt> {
        self.interactions
            .iter()
            .filter_map(|interaction| match interaction {
                Interaction::Bolt(bolt) => Some(bolt),
                _ => None,
            })
    }

    pub fn joints(&self) -> impl Iterator<Item = &Joint> {
        self.interactions
            .iter()
            .filter_map(|interaction| match interaction {
                Interaction::Joint(joint) => Some(joint),
                _ => None,
            })
    }

    pub(crate) fn is_stressed_before_any_load(&self) -> bool {
        self.bolts().next().is_some()
            || self
                .contacts()
                .any(|contact| contact.clearance_m.is_some_and(|gap| gap < 0.))
    }

    pub fn is_assembly(&self) -> bool {
        self.interactions
            .iter()
            .any(|interaction| !matches!(interaction, Interaction::Bonded { .. }))
    }

    pub(super) fn assembly_capability(&self) -> Result<Capability, CaseError> {
        let small: Vec<bool> = self
            .steps
            .iter()
            .map(|step| match step.analysis {
                Analysis::Static { displacement, .. } => {
                    Ok(displacement == DisplacementTheory::Small)
                }
                _ => Err(CaseError::UnsupportedAnalysis(format!(
                    "contact, bolts and joints in a {} step. They need static steps. This combination",
                    step.analysis.name()
                ))),
            })
            .collect::<Result<_, _>>()?;
        if small.iter().any(|other| *other != small[0]) {
            return Err(CaseError::UnsupportedAnalysis(
                "a mix of small and large displacement steps in one case".into(),
            ));
        }
        if self
            .steps
            .iter()
            .flat_map(|step| &step.conditions)
            .any(|condition| matches!(condition.kind, ConditionKind::UniformTemperature { .. }))
        {
            return Err(CaseError::UnsupportedAnalysis(
                "a temperature together with contact, bolts or joints. This combination".into(),
            ));
        }
        let is_linear = small.len() == 1 && small[0] && !self.has_plastic_material();
        Ok(
            if self.bolts().next().is_some() || self.joints().next().is_some() {
                Capability::BoltedJoints
            } else if self.contacts().any(|contact| {
                contact.sliding == Sliding::Large
                    || contact.is_self_contact()
                    || matches!(contact.behaviour, ContactBehaviour::Friction { .. })
            }) {
                Capability::FrictionContact
            } else if is_linear && self.contacts().all(Contact::is_bonded) {
                Capability::LinearStaticAssembly
            } else {
                Capability::BondedFrictionlessContact
            },
        )
    }

    pub(super) fn check_interactions(&self) -> Result<(), CaseError> {
        for (index, interaction) in self.interactions.iter().enumerate() {
            for name in interaction.bodies() {
                if !self.bodies.iter().any(|body| body.name == *name) {
                    return Err(CaseError::UnknownName {
                        field: format!("interactions[{index}].bodies"),
                        name: name.to_string(),
                    });
                }
            }
            if let Interaction::Bolt(Bolt {
                model: BoltModel::Simple { material, .. },
                ..
            }) = interaction
            {
                let known = self.materials.iter().find(|known| known.name == *material);
                let known = known.ok_or_else(|| CaseError::UnknownName {
                    field: format!("interactions[{index}].material"),
                    name: material.to_string(),
                })?;
                if known.elastic.is_none() {
                    return Err(CaseError::MissingProperty {
                        material: material.to_string(),
                        property: "elastic",
                        analysis: self.capability.id(),
                    });
                }
            }
        }
        let is_small = self.steps.iter().any(|step| {
            matches!(
                step.analysis,
                Analysis::Static {
                    displacement: DisplacementTheory::Small,
                    ..
                }
            )
        });
        if is_small
            && let Some(contact) = self
                .contacts()
                .find(|contact| contact.sliding == Sliding::Large)
        {
            return Err(CaseError::InvalidStep {
                step: format!("contact {}", contact.name),
                detail: "large sliding needs steps with \"displacement\": \"large\", because the surfaces must follow the movement".into(),
            });
        }
        let pairs: Vec<_> = self
            .contacts()
            .map(|contact| {
                let mut surfaces: Vec<_> = contact.surfaces.iter().collect();
                surfaces.sort();
                (surfaces, &contact.name)
            })
            .collect();
        for (index, (surfaces, name)) in pairs.iter().enumerate() {
            if let Some((_, other)) = pairs[..index].iter().find(|(known, _)| known == surfaces) {
                return Err(CaseError::InvalidStep {
                    step: format!("contact {name}"),
                    detail: format!(
                        "it names the same two surfaces as contact {other}. Each pair may be in contact only once, or its force would count twice"
                    ),
                });
            }
        }
        Ok(())
    }
}
