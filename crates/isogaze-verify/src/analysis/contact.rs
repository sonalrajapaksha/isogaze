use super::shared::largest_or_nan;
use crate::{
    CheckOutcome, ReportCheck, ReportError, Verdict, check_outcome, measurement, resultant,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AssemblyEvidence {
    pub contacts: Vec<ContactResult>,
    pub bolts: Vec<BoltResult>,
    pub parts: Vec<PartBalance>,
    pub undeclared_overlaps: Vec<PartOverlap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_above_strength: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactResult {
    pub name: String,
    pub bonded: bool,
    pub small_sliding: bool,
    pub may_stay_open: bool,
    pub force_on_first_n: [f64; 3],
    pub pressing_force_n: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_error_relative: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_against_stress_relative: Option<f64>,
    pub largest_pressure_pa: f64,
    pub largest_slip_m: f64,
    pub penetration_m: f64,
    pub initial_overlap_m: f64,
    pub clearance_given: bool,
    pub element_edge_m: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoltResult {
    pub name: String,
    pub preload_n: f64,
    pub force_after_tightening_n: f64,
    pub force_n: f64,
    pub section_area_m2: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength_pa: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartBalance {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_force_n: Option<f64>,
    pub stabilisation_n: f64,
    pub stabilisation_relative: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartOverlap {
    pub first: String,
    pub second: String,
    pub depth_m: f64,
    pub element_edge_m: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ContactLimits {
    pub part_balance_relative: f64,
    pub stabilisation_relative: f64,
    pub penetration_to_edge: f64,
    pub initial_overlap_to_edge: f64,
    pub small_slip_to_edge: f64,
    pub pressure_error_relative: f64,
    pub pressure_against_stress_relative: f64,
    pub preload_relative: f64,
    pub least_preload_to_strength: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct AssemblyStep<'a> {
    pub name: &'a str,
    pub scale_n: f64,
    pub found: &'a AssemblyEvidence,
}

fn scale_of(steps: &[AssemblyStep]) -> f64 {
    largest_or_nan(steps.iter().map(|step| step.scale_n))
}

fn listed(names: impl Iterator<Item = String>) -> String {
    let mut names: Vec<_> = names.collect();
    names.sort();
    names.dedup();
    names.join(", ")
}

fn worst<T>(items: Vec<(f64, T)>) -> Option<(f64, T)> {
    items.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))
}

pub fn pair_forces(
    steps: &[AssemblyStep],
    limits: &ContactLimits,
) -> Result<ReportCheck, ReportError> {
    let scale = scale_of(steps);
    let found = steps
        .iter()
        .flat_map(|step| &step.found.parts)
        .filter_map(|part| Some((part.net_force_n? / scale, part.name.clone())))
        .collect();
    let outcome = match worst(found) {
        None => CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "Joints hold every part, and the solver does not report the force of a joint."
                .into(),
            evidence: Vec::new(),
        },
        Some((net, name)) => check_outcome(
            net.is_finite() && net <= limits.part_balance_relative,
            "The loads, supports, contacts and bolts of each part balance.",
            &format!(
                "The forces on {name} do not balance, so a contact force is wrong or missing."
            ),
            vec![measurement("largest_net_force_relative", "1", net)],
        ),
    };
    ReportCheck::new(
        "contact.pair-forces",
        1,
        "For each part and step, add the loads, the support reactions, the reported force of each contact and the force of each simple bolt. Divide the sum by the largest force of all steps. Parts with a joint are left out.",
        limits.part_balance_relative,
        outcome,
    )
}

pub fn stabilisation(
    steps: &[AssemblyStep],
    limits: &ContactLimits,
) -> Result<ReportCheck, ReportError> {
    let found = steps
        .iter()
        .flat_map(|step| &step.found.parts)
        .map(|part| (part.stabilisation_relative, part.name.clone()))
        .collect();
    let (share, name) = worst(found).unwrap_or((f64::NAN, String::new()));
    ReportCheck::new(
        "contact.stabilisation",
        1,
        "Parts that only contact holds get very soft springs, so that the equations have a solution before the contact closes. For each part and axis, divide the force in the springs by the other forces on the part along that axis.",
        limits.stabilisation_relative,
        check_outcome(
            share.is_finite() && share <= limits.stabilisation_relative,
            "The soft springs carry next to nothing, so the contacts and supports hold every part.",
            &format!(
                "The soft springs carry part of the load on {name}, so this part hangs free or slides away. Add the missing contact, friction, bolt or support."
            ),
            vec![measurement("largest_spring_force_relative", "1", share)],
        ),
    )
}

pub fn open_pairs(steps: &[AssemblyStep]) -> Result<ReportCheck, ReportError> {
    let scale = scale_of(steps);
    let names = steps
        .first()
        .map(|step| step.found.contacts.as_slice())
        .unwrap_or_default();
    let never_touches = |index: usize| {
        steps.iter().all(|step| {
            step.found
                .contacts
                .get(index)
                .is_none_or(|contact| contact.largest_pressure_pa <= 0. && !contact.bonded)
        })
    };
    let is_idle_bond = |index: usize| {
        steps.iter().all(|step| {
            step.found.contacts.get(index).is_none_or(|contact| {
                contact.bonded && resultant(contact.force_on_first_n) <= 1e-9 * scale
            })
        })
    };
    let open = listed(
        names
            .iter()
            .enumerate()
            .filter(|(index, contact)| !contact.may_stay_open && never_touches(*index))
            .map(|(_, contact)| contact.name.clone()),
    );
    let idle = names.len()
        - names
            .iter()
            .enumerate()
            .filter(|(index, _)| !never_touches(*index) && !is_idle_bond(*index))
            .count();
    ReportCheck::new(
        "contact.open-pairs",
        1,
        "Find the contacts that never carry a pressure at the end of a step. A contact that is allowed to stay open is left out.",
        (),
        check_outcome(
            open.is_empty(),
            "Every contact that should close carries a force.",
            &format!(
                "These contacts never touch: {open}. The parts may be in the wrong place or the load may pull them apart. Correct that, or set may_stay_open if the gap is intended."
            ),
            vec![measurement("contacts_without_force", "1", idle as f64)],
        ),
    )
}

pub fn penetration(
    steps: &[AssemblyStep],
    limits: &ContactLimits,
) -> Result<ReportCheck, ReportError> {
    let contacts = || steps.iter().flat_map(|step| &step.found.contacts);
    let depth = worst(
        contacts()
            .map(|contact| {
                (
                    contact.penetration_m / contact.element_edge_m,
                    contact.name.clone(),
                )
            })
            .collect(),
    )
    .unwrap_or((0., String::new()));
    let start = worst(
        contacts()
            .filter(|contact| !contact.clearance_given && !contact.bonded)
            .map(|contact| {
                (
                    contact.initial_overlap_m / contact.element_edge_m,
                    contact.name.clone(),
                )
            })
            .collect(),
    )
    .unwrap_or((0., String::new()));
    let is_deep = depth.0.is_nan() || depth.0 > limits.penetration_to_edge;
    let detail = if is_deep {
        format!(
            "The surfaces of {} pass through each other after the solve. Use a finer mesh there, or large sliding.",
            depth.1
        )
    } else {
        format!(
            "The meshes of {} overlap before any load, which presses the parts apart like a press fit. Set clearance_m to a negative value if this is intended, to 0 if the parts just touch, or correct their place.",
            start.1
        )
    };
    ReportCheck::new(
        "contact.penetration",
        1,
        "Measure how far the deformed surfaces of each pair lie inside each other, and how far they did before the load. Divide both by the size of an element.",
        serde_json::json!({
            "after_the_solve": limits.penetration_to_edge,
            "before_the_load": limits.initial_overlap_to_edge,
        }),
        check_outcome(
            !is_deep && start.0 <= limits.initial_overlap_to_edge,
            "The parts do not pass through each other.",
            &detail,
            vec![
                measurement("largest_penetration_to_element", "1", depth.0),
                measurement("largest_initial_overlap_to_element", "1", start.0),
            ],
        ),
    )
}

pub fn missing_pairs(
    steps: &[AssemblyStep],
    limits: &ContactLimits,
) -> Result<ReportCheck, ReportError> {
    let overlaps = steps
        .iter()
        .flat_map(|step| &step.found.undeclared_overlaps)
        .map(|overlap| {
            (
                overlap.depth_m / overlap.element_edge_m,
                (overlap.first.clone(), overlap.second.clone()),
            )
        })
        .collect();
    let (depth, (first, second)) = worst(overlaps).unwrap_or_default();
    ReportCheck::new(
        "contact.missing-pair",
        1,
        "Look for parts that lie inside each other after the solve although the case names no contact, bolt or joint between them.",
        limits.penetration_to_edge,
        check_outcome(
            depth <= limits.penetration_to_edge,
            "No part passes through another part without a contact between them.",
            &format!(
                "{first} passes through {second}, and the case names no contact between them. Add the contact."
            ),
            vec![measurement("deepest_overlap_to_element", "1", depth)],
        ),
    )
}

pub fn small_sliding(
    steps: &[AssemblyStep],
    limits: &ContactLimits,
) -> Result<ReportCheck, ReportError> {
    let found: Vec<_> = steps
        .iter()
        .flat_map(|step| &step.found.contacts)
        .filter(|contact| contact.small_sliding && !contact.bonded)
        .map(|contact| {
            (
                contact.largest_slip_m / contact.element_edge_m,
                contact.name.clone(),
            )
        })
        .collect();
    let outcome = match worst(found) {
        None => CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "No contact assumes small sliding.".into(),
            evidence: Vec::new(),
        },
        Some((slip, name)) => check_outcome(
            slip.is_finite() && slip <= limits.small_slip_to_edge,
            "The surfaces slide by a small part of an element only.",
            &format!(
                "The surfaces of {name} slide too far for the assumption of small sliding. Set \"sliding\" and \"displacement\" to \"large\"."
            ),
            vec![measurement("largest_slip_to_element", "1", slip)],
        ),
    };
    ReportCheck::new(
        "contact.small-sliding",
        1,
        "Compare the largest slip of each contact that assumes small sliding with the size of an element.",
        limits.small_slip_to_edge,
        outcome,
    )
}

pub fn pressure_resolution(
    steps: &[AssemblyStep],
    limits: &ContactLimits,
) -> Result<ReportCheck, ReportError> {
    let found = steps
        .iter()
        .flat_map(|step| &step.found.contacts)
        .filter_map(|contact| {
            let (error, limit) = contact
                .pressure_error_relative
                .map(|error| (error, limits.pressure_error_relative))
                .or_else(|| {
                    let error = contact.pressure_against_stress_relative?;
                    Some((error, limits.pressure_against_stress_relative))
                })?;
            Some((error / limit, (error, contact.name.clone())))
        })
        .collect();
    let outcome = match worst(found) {
        None => CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "No contact has a pressure that can be compared with its force.".into(),
            evidence: Vec::new(),
        },
        Some((share_of_limit, (error, name))) => {
            let is_resolved = share_of_limit.is_finite() && share_of_limit <= 1.;
            CheckOutcome {
                verdict: if is_resolved {
                    Verdict::Pass
                } else {
                    Verdict::Warn
                },
                reason: if is_resolved {
                    "The contact pressure adds up to the force between the parts.".into()
                } else {
                    format!(
                        "The contact pressure of {name} does not add up to the force between the parts, so do not use this pressure. The force and the movement of the parts can still be right. Use smaller elements on both surfaces, above all along curves."
                    )
                },
                evidence: vec![measurement("largest_pressure_error_relative", "1", error)],
            }
        }
    };
    ReportCheck::new(
        "contact.pressure-resolution",
        1,
        "Add up the pressure at the nodes over each contact surface and compare the result with the contact force of the solver along the same direction. A curved surface with friction and a surface that encloses a part have no such force. There, compare the pressure with the normal stress of the material below the surface, with the wider limit. Skip bonded contacts.",
        [
            limits.pressure_error_relative,
            limits.pressure_against_stress_relative,
        ],
        outcome,
    )
}

fn without_bolts() -> CheckOutcome {
    CheckOutcome {
        verdict: Verdict::NotApplicable,
        reason: "The case has no bolt.".into(),
        evidence: Vec::new(),
    }
}

pub fn preload_kept(
    steps: &[AssemblyStep],
    limits: &ContactLimits,
) -> Result<ReportCheck, ReportError> {
    let errors = steps
        .iter()
        .flat_map(|step| &step.found.bolts)
        .map(|bolt| {
            (
                (bolt.force_after_tightening_n / bolt.preload_n - 1.).abs(),
                bolt.name.clone(),
            )
        })
        .collect();
    ReportCheck::new(
        "bolt.preload",
        1,
        "Read the force at the cut of each bolt after the tightening and compare it with the requested preload.",
        limits.preload_relative,
        match worst(errors) {
            None => without_bolts(),
            Some((error, name)) => check_outcome(
                error.is_finite() && error <= limits.preload_relative,
                "Every bolt has its preload before the load starts.",
                &format!("Bolt {name} did not reach its preload."),
                vec![measurement("largest_preload_error", "1", error)],
            ),
        },
    )
}

pub fn bolt_strength(steps: &[AssemblyStep]) -> Result<ReportCheck, ReportError> {
    let bolts: Vec<_> = steps.iter().flat_map(|step| &step.found.bolts).collect();
    let used = worst(
        bolts
            .iter()
            .filter_map(|bolt| {
                let largest = bolt.force_n.max(bolt.force_after_tightening_n);
                Some((
                    largest / bolt.section_area_m2 / bolt.strength_pa?,
                    bolt.name.clone(),
                ))
            })
            .collect(),
    );
    let loose = listed(
        bolts
            .iter()
            .filter(|bolt| bolt.force_n.is_nan() || bolt.force_n <= 0.)
            .map(|bolt| bolt.name.clone()),
    );
    let outcome = if bolts.is_empty() {
        without_bolts()
    } else if !loose.is_empty() {
        check_outcome(
            false,
            "",
            &format!("The load takes all tension out of {loose}. A real bolt is loose then."),
            Vec::new(),
        )
    } else {
        match used {
            None => CheckOutcome {
                verdict: Verdict::NotApplicable,
                reason: "The materials of the bolts name no strength, so the bolt stress cannot be judged.".into(),
                evidence: Vec::new(),
            },
            Some((share, name)) => check_outcome(
                share <= 1.,
                "The mean stress in every bolt stays below its strength.",
                &format!("The mean stress in bolt {name} is above the strength of its material. Use a larger bolt, a stronger one or less preload."),
                vec![measurement("largest_stress_to_strength", "1", share)],
            ),
        }
    };
    ReportCheck::new(
        "bolt.strength",
        1,
        "Divide the largest force of each bolt by its section and by the strength of its material. A bolt without tension also fails.",
        1.,
        outcome,
    )
}

pub fn low_preload(
    steps: &[AssemblyStep],
    limits: &ContactLimits,
) -> Result<ReportCheck, ReportError> {
    let bolts: Vec<_> = steps.iter().flat_map(|step| &step.found.bolts).collect();
    let least = bolts
        .iter()
        .filter_map(|bolt| {
            Some((
                bolt.preload_n / bolt.section_area_m2 / bolt.strength_pa?,
                bolt,
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let outcome = match least {
        _ if bolts.is_empty() => without_bolts(),
        None => CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The materials of the bolts name no strength, so the preload cannot be judged."
                .into(),
            evidence: Vec::new(),
        },
        Some((share, bolt)) => {
            let is_usual = share >= limits.least_preload_to_strength;
            CheckOutcome {
                verdict: if is_usual {
                    Verdict::Pass
                } else {
                    Verdict::Warn
                },
                reason: if is_usual {
                    "Every preload uses a usual part of the strength of its bolt.".into()
                } else {
                    format!(
                        "The preload of bolt {} is only {:.3e} N, far less than a tightened bolt of this size carries. Write the preload in newtons, not in kilonewtons. A bolt that is tight by hand only is correct as it is.",
                        bolt.name, bolt.preload_n
                    )
                },
                evidence: vec![measurement("smallest_preload_to_strength", "1", share)],
            }
        }
    };
    ReportCheck::new(
        "bolt.low-preload",
        1,
        "Divide the requested preload of each bolt by its section and by the strength of its material. Engineers normally tighten a bolt to more than half of its strength.",
        limits.least_preload_to_strength,
        outcome,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: ContactLimits = ContactLimits {
        part_balance_relative: 0.01,
        stabilisation_relative: 0.005,
        penetration_to_edge: 0.05,
        initial_overlap_to_edge: 0.02,
        small_slip_to_edge: 0.5,
        pressure_error_relative: 0.1,
        pressure_against_stress_relative: 0.25,
        preload_relative: 1e-3,
        least_preload_to_strength: 0.05,
    };

    fn sound() -> AssemblyEvidence {
        AssemblyEvidence {
            contacts: vec![ContactResult {
                name: "seat".into(),
                bonded: false,
                small_sliding: true,
                may_stay_open: false,
                force_on_first_n: [0., 0., 100.],
                pressing_force_n: 100.,
                pressure_error_relative: Some(0.01),
                pressure_against_stress_relative: None,
                largest_pressure_pa: 1e6,
                largest_slip_m: 1e-6,
                penetration_m: 1e-6,
                initial_overlap_m: 0.,
                clearance_given: false,
                element_edge_m: 1e-3,
            }],
            bolts: vec![BoltResult {
                name: "m10".into(),
                preload_n: 100.,
                force_after_tightening_n: 100.,
                force_n: 110.,
                section_area_m2: 1e-6,
                strength_pa: Some(2e8),
            }],
            parts: vec![PartBalance {
                name: "block".into(),
                net_force_n: Some(0.1),
                stabilisation_n: 0.01,
                stabilisation_relative: 1e-5,
            }],
            undeclared_overlaps: Vec::new(),
            volume_above_strength: None,
        }
    }

    fn failures(edit: fn(&mut AssemblyEvidence)) -> Vec<String> {
        let mut found = sound();
        edit(&mut found);
        let steps = [AssemblyStep {
            name: "press",
            scale_n: 100.,
            found: &found,
        }];
        [
            pair_forces(&steps, &LIMITS),
            stabilisation(&steps, &LIMITS),
            open_pairs(&steps),
            penetration(&steps, &LIMITS),
            missing_pairs(&steps, &LIMITS),
            small_sliding(&steps, &LIMITS),
            pressure_resolution(&steps, &LIMITS),
            preload_kept(&steps, &LIMITS),
            bolt_strength(&steps),
            low_preload(&steps, &LIMITS),
        ]
        .into_iter()
        .map(Result::unwrap)
        .filter(|check| matches!(check.outcome.verdict, Verdict::Fail | Verdict::Warn))
        .map(|check| check.id)
        .collect()
    }

    #[test]
    fn each_mistake_is_found_by_its_own_check() {
        type Edit = fn(&mut AssemblyEvidence);
        assert_eq!(failures(|_| {}), [""; 0]);
        let mistakes: [(&str, Edit); 12] = [
            ("contact.pair-forces", |a| a.parts[0].net_force_n = Some(5.)),
            ("contact.pair-forces", |a| {
                a.parts[0].net_force_n = Some(f64::NAN);
            }),
            ("contact.stabilisation", |a| {
                a.parts[0].stabilisation_relative = 0.5
            }),
            ("contact.open-pairs", |a| {
                a.contacts[0].largest_pressure_pa = 0.;
            }),
            ("contact.penetration", |a| {
                a.contacts[0].penetration_m = 1e-4
            }),
            ("contact.penetration", |a| {
                a.contacts[0].initial_overlap_m = 1e-4;
            }),
            ("contact.missing-pair", |a| {
                a.undeclared_overlaps.push(PartOverlap {
                    first: "arm".into(),
                    second: "plate".into(),
                    depth_m: 1e-3,
                    element_edge_m: 1e-3,
                });
            }),
            ("contact.small-sliding", |a| {
                a.contacts[0].largest_slip_m = 1e-3;
            }),
            ("contact.pressure-resolution", |a| {
                a.contacts[0].pressure_error_relative = Some(0.8);
            }),
            ("bolt.preload", |a| {
                a.bolts[0].force_after_tightening_n = 50.;
            }),
            ("bolt.strength", |a| a.bolts[0].force_n = 0.),
            ("bolt.low-preload", |a| {
                a.bolts[0].preload_n = 0.1;
                a.bolts[0].force_after_tightening_n = 0.1;
            }),
        ];
        for (check, edit) in mistakes {
            assert_eq!(failures(edit), [check]);
        }
    }
}
