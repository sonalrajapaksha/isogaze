use super::{SolidModel, assembly::Assembly, shape::Shape};
use crate::{
    general::{
        Analysis, BoltModel, Condition, ConditionKind, ContactBehaviour, DisplacementTheory,
        Expansion, Hardening, Interaction, JointMotion, Material, Sliding, Step, Thermal,
    },
    general_evidence::{AnalysisEvidence, GeneralEvidence},
    geometry::{norm, subtract},
    solid::Elements,
};
use isogaze_verify::{Capability, Conditions, Covered, Parameter};
use std::collections::{BTreeMap, BTreeSet};

const HEXAHEDRON_EDGES: [[usize; 2]; 12] = [
    [0, 1],
    [1, 2],
    [2, 3],
    [3, 0],
    [4, 5],
    [5, 6],
    [6, 7],
    [7, 4],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
];
const TETRAHEDRON_EDGES: [[usize; 2]; 6] = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];

pub(super) type Parameters = BTreeMap<String, Parameter>;

struct Numbers(Parameters);

impl Numbers {
    fn add(&mut self, name: &str, value: f64, covered: Covered) {
        self.0
            .insert(name.into(), Parameter::new(value, "1", covered));
    }
}

pub(super) fn known(model: &SolidModel) -> Conditions {
    describe_parts(
        model,
        Shape::of(&model.mesh).map(|shape| (shape, vec![shape])),
    )
}

pub(super) fn known_assembly(model: &SolidModel, assembly: &Assembly) -> Conditions {
    let parts = assembly.shapes(model);
    describe_parts(model, Shape::around(&model.mesh.points).zip(parts))
}

fn describe_parts(model: &SolidModel, shapes: Option<(Shape, Vec<Shape>)>) -> Conditions {
    let mesh = match model.mesh.elements {
        Elements::Hexahedra(_) => "linear hexahedra",
        Elements::QuadraticHexahedra(_) => "quadratic hexahedra",
        Elements::QuadraticTetrahedra(_) => "quadratic tetrahedra",
    };
    let mut conditions = Conditions {
        setting: [("mesh".into(), mesh.into())].into(),
        ..Conditions::default()
    };
    let (Some((whole, parts)), Some(quality)) = (shapes, model.quality()) else {
        conditions.not_comparable = Some(
            "a part is not a block, a cylinder about the z axis or an eighth of a sphere, so no number describes its shape"
                .into(),
        );
        return conditions;
    };
    conditions.features = features(model, &whole, &parts);
    let mut numbers = Numbers(Parameters::new());
    let thinnest = parts
        .iter()
        .map(|part| part.sizes[2])
        .fold(f64::INFINITY, f64::min);
    for (name, side) in [
        ("longest_to_thinnest_side", 0),
        ("middle_to_thinnest_side", 1),
    ] {
        numbers.add(
            name,
            largest(parts.iter().map(|part| part.sizes[side] / part.sizes[2])),
            Covered::Between,
        );
    }
    if model.case.is_assembly() {
        numbers.add("parts", parts.len() as f64, Covered::AtMostLargest);
        let friction = model
            .case
            .contacts()
            .filter_map(|contact| match contact.behaviour {
                ContactBehaviour::Friction {
                    friction_coefficient,
                } => Some(friction_coefficient),
                _ => None,
            })
            .reduce(f64::max);
        if let Some(friction) = friction {
            numbers.add("friction_coefficient", friction, Covered::Between);
        }
    }
    numbers.add(
        "thinnest_side_to_longest_edge",
        thinnest / longest_edge(model),
        Covered::AtLeastSmallest,
    );
    numbers.add(
        "scaled_jacobian",
        quality.minimum_scaled_jacobian,
        Covered::AtLeastSmallest,
    );
    numbers.add(
        "aspect_ratio",
        quality.maximum_aspect_ratio,
        Covered::AtMostLargest,
    );
    let capability = model.case.capability();
    if !matches!(
        capability,
        Capability::SteadyConduction | Capability::TransientConduction
    ) {
        mechanical_numbers(&mut numbers, model);
    }
    if matches!(
        capability,
        Capability::SteadyConduction | Capability::TransientConduction | Capability::ThermalStress
    ) {
        thermal_numbers(&mut numbers, model, thinnest);
    }
    for step in model.case.steps() {
        step_numbers(&mut numbers, model, step, thinnest);
    }
    conditions.parameters = numbers.0;
    conditions
}

fn longest_edge(model: &SolidModel) -> f64 {
    let edges: &[[usize; 2]] = match model.mesh.elements {
        Elements::Hexahedra(_) | Elements::QuadraticHexahedra(_) => &HEXAHEDRON_EDGES,
        Elements::QuadraticTetrahedra(_) => &TETRAHEDRON_EDGES,
    };
    let point = |node: usize| model.mesh.points[node];
    model
        .mesh
        .elements
        .iter()
        .flat_map(|element| {
            edges
                .iter()
                .map(|&[a, b]| norm(subtract(point(element[a]), point(element[b]))))
        })
        .fold(0., f64::max)
}

fn interactions(model: &SolidModel) -> BTreeSet<&'static str> {
    model
        .case
        .interactions()
        .iter()
        .map(|interaction| match interaction {
            Interaction::Bonded { .. } => "shared mesh",
            Interaction::Contact(contact) => {
                match (
                    &contact.behaviour,
                    contact.sliding,
                    contact.is_self_contact(),
                ) {
                    (ContactBehaviour::Bonded, ..) => "bonded surfaces",
                    (_, _, true) => "self contact",
                    (ContactBehaviour::Frictionless, Sliding::Small, _) => "frictionless contact",
                    (ContactBehaviour::Frictionless, Sliding::Large, _) => {
                        "frictionless contact with large sliding"
                    }
                    (_, Sliding::Small, _) => "friction",
                    (_, Sliding::Large, _) => "friction with large sliding",
                }
            }
            Interaction::Bolt(bolt) => match bolt.model {
                BoltModel::Detailed => "detailed bolt",
                BoltModel::Simple { .. } => "simple bolt",
            },
            Interaction::Joint(joint) => match joint.motion {
                JointMotion::RigidLink => "rigid link",
                JointMotion::Hinge { .. } => "hinge",
                JointMotion::Slider { .. } => "slider",
            },
        })
        .collect()
}

fn features(model: &SolidModel, shape: &Shape, parts: &[Shape]) -> BTreeMap<String, String> {
    let steps = model.case.steps();
    let conditions = || steps.iter().flat_map(|step| &step.conditions);
    let mut loads: BTreeSet<String> = conditions()
        .filter_map(|condition| load(condition, shape))
        .collect();
    loads.extend(steps.iter().filter_map(|step| match step.analysis {
        Analysis::Harmonic {
            base_acceleration: Some(shaking),
            ..
        } => Some(format!(
            "shaking along {}",
            shape.direction(shaking.vector_m_s2)
        )),
        _ => None,
    }));
    let supports = conditions()
        .filter_map(|condition| match condition.kind {
            ConditionKind::Fixed {
                axes: [true, true, true],
            } => Some("clamped"),
            ConditionKind::Fixed { .. } => Some("guided"),
            _ => None,
        })
        .collect();
    let analyses: Vec<_> = steps.iter().map(describe).collect();
    let mut features = BTreeMap::from([
        (
            "shape",
            listed(parts.iter().map(|part| part.class).collect()),
        ),
        ("steps", analyses.join(", then ")),
        ("loads", listed(loads)),
        ("supports", listed(supports)),
        (
            "bodies",
            if model.case.is_assembly() {
                listed(interactions(model))
            } else if model.bodies.len() == 1 {
                "one".into()
            } else {
                "bonded".into()
            },
        ),
    ]);
    let hardening: BTreeSet<_> = materials(model)
        .filter_map(|material| material.plastic.as_ref())
        .map(|plastic| match plastic.hardening {
            Hardening::Isotropic => "isotropic",
            Hardening::Kinematic => "kinematic",
            Hardening::Combined => "combined",
        })
        .collect();
    if !hardening.is_empty() {
        features.insert("hardening", listed(hardening));
    }
    features
        .into_iter()
        .map(|(name, value)| (name.into(), value))
        .collect()
}

fn listed<T: AsRef<str>>(words: BTreeSet<T>) -> String {
    if words.is_empty() {
        return "none".into();
    }
    let words: Vec<_> = words.iter().map(AsRef::as_ref).collect();
    words.join(" and ")
}

const fn describe(step: &Step) -> &'static str {
    match step.analysis {
        Analysis::Static {
            displacement: DisplacementTheory::Small,
            ..
        } => "static with small displacement",
        Analysis::Static {
            displacement: DisplacementTheory::Large,
            ..
        } => "static with large displacement",
        Analysis::Visco {
            displacement: DisplacementTheory::Small,
            ..
        } => "visco with small displacement",
        Analysis::Visco {
            displacement: DisplacementTheory::Large,
            ..
        } => "visco with large displacement",
        Analysis::Frequency { .. } => "natural frequencies",
        Analysis::Buckling { .. } => "buckling",
        Analysis::Harmonic { .. } => "harmonic response",
        Analysis::Transient { .. } => "transient response",
        Analysis::RandomVibration { .. } => "random vibration",
        Analysis::ResponseSpectrum { .. } => "response spectrum",
        Analysis::Fatigue { .. } => "fatigue",
        Analysis::SteadyHeat => "steady heat",
        Analysis::TransientHeat { .. } => "transient heat",
        Analysis::SteadyFlow | Analysis::NaturalConvection { .. } => "flow",
    }
}

fn load(condition: &Condition, shape: &Shape) -> Option<String> {
    let words = match condition.kind {
        ConditionKind::SurfaceForce { force_n } => {
            format!("force along {}", shape.direction(force_n))
        }
        ConditionKind::Moment { vector_n_m } => {
            format!("moment about {}", shape.direction(vector_n_m))
        }
        ConditionKind::Displacement { displacement_m } => {
            let moved = displacement_m.map(Option::unwrap_or_default);
            if moved == [0.; 3] {
                return None;
            }
            format!("displacement along {}", shape.direction(moved))
        }
        ConditionKind::Pressure { .. } => "pressure".into(),
        ConditionKind::UniformTemperature { .. } => "uniform temperature".into(),
        ConditionKind::Temperature { .. } => "surface temperature".into(),
        ConditionKind::HeatFlux { .. } => "heat flux".into(),
        ConditionKind::Convection { .. } => "convection".into(),
        ConditionKind::HeatSource { .. } => "heat source".into(),
        _ => return None,
    };
    Some(if condition.history.is_empty() {
        words
    } else {
        format!("{words} that changes in time")
    })
}

fn materials(model: &SolidModel) -> impl Iterator<Item = &Material> {
    model.bodies.iter().map(|body| &body.material)
}

fn largest(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(f64::NEG_INFINITY, f64::max)
}

fn contrast(values: impl Iterator<Item = f64> + Clone) -> f64 {
    let smallest = values.clone().fold(f64::INFINITY, f64::min);
    if smallest.is_infinite() {
        1.
    } else {
        largest(values) / smallest
    }
}

fn mechanical_numbers(numbers: &mut Numbers, model: &SolidModel) {
    let poisson = largest(materials(model).filter_map(|known| known.reference_poisson_ratio()));
    let moduli: Vec<f64> = materials(model)
        .filter_map(|known| known.reference_young_modulus_pa())
        .collect();
    numbers.add("poisson_ratio", poisson, Covered::Between);
    numbers.add(
        "stiffness_contrast",
        contrast(moduli.into_iter()),
        Covered::AtMostLargest,
    );
}

fn thermal_numbers(numbers: &mut Numbers, model: &SolidModel, thinnest: f64) {
    let laws: Vec<Thermal> = materials(model).filter_map(|known| known.thermal).collect();
    let conductivities = laws.iter().map(|law| law.conductivity_w_m_k);
    let lowest = conductivities.clone().fold(f64::INFINITY, f64::min);
    let film = model
        .case
        .steps()
        .iter()
        .flat_map(|step| &step.conditions)
        .filter_map(|condition| match condition.kind {
            ConditionKind::Convection {
                film_coefficient_w_m2_k,
                ..
            } => Some(film_coefficient_w_m2_k),
            _ => None,
        })
        .fold(0., f64::max);
    numbers.add(
        "biot_number",
        film * thinnest / lowest,
        Covered::AtMostLargest,
    );
    numbers.add(
        "conductivity_contrast",
        contrast(conductivities),
        Covered::AtMostLargest,
    );
}

fn step_numbers(numbers: &mut Numbers, model: &SolidModel, step: &Step, thinnest: f64) {
    match step.analysis {
        Analysis::Frequency { modes, .. } | Analysis::Buckling { modes } => {
            numbers.add("modes", f64::from(modes), Covered::AtMostLargest);
        }
        Analysis::Harmonic { damping_ratio, .. } => {
            numbers.add("damping_ratio", damping_ratio, Covered::Between);
        }
        Analysis::TransientHeat {
            duration_s,
            time_step_s,
        } => {
            let diffusivity = largest(materials(model).filter_map(|material| {
                let law = material.thermal?;
                Some(law.conductivity_w_m_k / (material.density_kg_m3? * law.specific_heat_j_kg_k?))
            }));
            let per_second = diffusivity / thinnest.powi(2);
            numbers.add("fourier_number", per_second * duration_s, Covered::Between);
            numbers.add(
                "time_step_fourier_number",
                per_second * time_step_s,
                Covered::AtMostLargest,
            );
        }
        Analysis::Static { .. }
        | Analysis::Visco { .. }
        | Analysis::Transient { .. }
        | Analysis::RandomVibration { .. }
        | Analysis::ResponseSpectrum { .. }
        | Analysis::Fatigue { .. }
        | Analysis::SteadyHeat
        | Analysis::SteadyFlow
        | Analysis::NaturalConvection { .. } => {}
    }
}

pub(super) fn reached(model: &SolidModel, found: &GeneralEvidence) -> Parameters {
    let mut numbers = Numbers(Parameters::new());
    let strain = |stresses: &BTreeMap<String, f64>| {
        largest(model.case.bodies().iter().filter_map(|body| {
            let modulus = model.case.material_of(body).reference_young_modulus_pa()?;
            Some(stresses.get(body.name.as_str())? / modulus)
        }))
    };
    match &found.details {
        AnalysisEvidence::Buckling(found) => {
            let factor = found.factors.first().copied().unwrap_or(f64::NAN).abs();
            numbers.add(
                "strain_at_buckling",
                factor * strain(&found.maximum_stress_pa),
                Covered::AtMostLargest,
            );
        }
        AnalysisEvidence::Harmonic(harmonic) => {
            let highest = largest(harmonic.sweep_hz.iter().copied());
            let first = harmonic.frequencies_hz.first().copied();
            numbers.add(
                "highest_to_first_natural_frequency",
                highest / first.unwrap_or(f64::NAN),
                Covered::AtMostLargest,
            );
        }
        AnalysisEvidence::Nonlinear(found) => {
            let steps = &found.steps;
            numbers.add(
                "displacement_to_longest_side",
                largest(steps.iter().map(|step| step.maximum_displacement_m)) / model.extent_m(),
                Covered::AtMostLargest,
            );
            numbers.add(
                "stress_to_stiffness",
                largest(
                    steps
                        .iter()
                        .map(|step| strain(&step.maximum_von_mises_stress_pa)),
                ),
                Covered::AtMostLargest,
            );
            let plastic = steps
                .iter()
                .filter_map(|step| step.maximum_plastic_strain.as_ref())
                .flat_map(BTreeMap::values);
            if model.case.capability() == Capability::MetalPlasticity {
                numbers.add(
                    "plastic_strain",
                    largest(plastic.copied()),
                    Covered::AtMostLargest,
                );
            }
        }
        AnalysisEvidence::Thermal(found)
            if model.case.capability() == Capability::ThermalStress =>
        {
            let free = |law: Expansion| {
                [found.minimum_k, found.maximum_k]
                    .map(|temperature| {
                        (law.coefficient_per_k * (temperature - law.stress_free_temperature_k))
                            .abs()
                    })
                    .into_iter()
                    .fold(0., f64::max)
            };
            numbers.add(
                "thermal_strain",
                largest(
                    materials(model)
                        .filter_map(|material| material.expansion)
                        .map(free),
                ),
                Covered::AtMostLargest,
            );
        }
        _ => {}
    }
    numbers.0
}
