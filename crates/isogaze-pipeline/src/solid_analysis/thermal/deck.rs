use super::super::{SolidModel, deck};
use crate::{
    SolveError,
    general::{Analysis, Condition, ConditionKind, Step, Target},
    solid_mesh::{SolidSurface, side_nodes},
};
use std::{collections::BTreeMap, fmt::Write, path::Path};

const MAX_INCREMENTS: u32 = 100_000;

pub(super) fn write(model: &SolidModel, directory: &Path) -> Result<&'static str, SolveError> {
    let steps = model.case.steps();
    let first = &steps[0];
    let static_step = steps
        .last()
        .filter(|step| matches!(step.analysis, Analysis::Static { .. }));
    let supports = static_step.map_or_else(Vec::new, |step| model.supports(step));
    let mut model_cards = deck::model(model, deck::MaterialCards { density: true });
    for (index, body) in model.bodies.iter().enumerate() {
        let section = format!("*SOLID SECTION,ELSET=SECTION{index},");
        let position = model_cards.find(&section).unwrap();
        let mut cards = String::new();
        if let Some(law) = body.material.thermal {
            writeln!(cards, "*CONDUCTIVITY\n{:.12e}", law.conductivity_w_m_k).unwrap();
            if let Some(heat) = law.specific_heat_j_kg_k {
                writeln!(cards, "*SPECIFIC HEAT\n{heat:.12e}").unwrap();
            }
        }
        if let Some(law) = body.material.expansion {
            writeln!(
                cards,
                "*EXPANSION,ZERO={:.12e}\n{:.12e}",
                law.stress_free_temperature_k, law.coefficient_per_k
            )
            .unwrap();
        }
        model_cards.insert_str(position, &cards);
    }
    deck::node_sets(&mut model_cards, model, &supports);
    let mut initial_nodes = BTreeMap::new();
    for (index, body) in model.case.bodies().iter().enumerate() {
        let temperature = body.initial_temperature_k.or(model.bodies[index]
            .material
            .expansion
            .map(|law| law.stress_free_temperature_k));
        if let Some(temperature) = temperature {
            for node in body_nodes(model, index) {
                set_temperature(&mut initial_nodes, node, temperature)?;
            }
        }
    }
    if !initial_nodes.is_empty() {
        model_cards.push_str("*INITIAL CONDITIONS,TYPE=TEMPERATURE\n");
        for (&node, &temperature) in &initial_nodes {
            writeln!(model_cards, "{},{temperature:.12e}", node + 1).unwrap();
        }
    }
    if let Analysis::TransientHeat {
        duration_s,
        time_step_s,
    } = first.analysis
    {
        if duration_s / time_step_s > f64::from(MAX_INCREMENTS) {
            return Err(SolveError::Unsupported(format!(
                "CalculiX heat transfer allows up to {MAX_INCREMENTS} increments"
            )));
        }
        writeln!(
            model_cards,
            "*AMPLITUDE,NAME=HEAT_CONSTANT\n0,1,{duration_s:.12e},1"
        )
        .unwrap();
        for (index, condition) in first.conditions.iter().enumerate() {
            if !condition.history.is_empty() {
                writeln!(model_cards, "*AMPLITUDE,NAME=HEAT_HISTORY{index}").unwrap();
                for point in &condition.history {
                    writeln!(model_cards, "{:.12e},{:.12e}", point.time_s, point.factor).unwrap();
                }
            }
        }
    }
    writeln!(model_cards, "*STEP,INC={MAX_INCREMENTS}").unwrap();
    match first.analysis {
        Analysis::SteadyHeat if static_step.is_some() => {
            model_cards.push_str("*UNCOUPLED TEMPERATURE-DISPLACEMENT,STEADY STATE\n")
        }
        Analysis::SteadyHeat => model_cards.push_str("*HEAT TRANSFER,STEADY STATE\n"),
        Analysis::TransientHeat {
            duration_s,
            time_step_s,
        } if static_step.is_none() => {
            writeln!(
                model_cards,
                "*HEAT TRANSFER,DIRECT\n{time_step_s:.12e},{duration_s:.12e}"
            )
            .unwrap();
        }
        Analysis::Static { .. } => model_cards.push_str("*STATIC\n"),
        _ => {
            return Err(SolveError::Unsupported(
                "this thermal step sequence has no CalculiX connector".into(),
            ));
        }
    }
    if !matches!(first.analysis, Analysis::Static { .. }) {
        heat_conditions(&mut model_cards, model, first)?;
        model_cards.push_str("*NODE PRINT,NSET=_NODES\nNT,RFL\n");
    }
    if let Some(step) = static_step {
        deck::fixed(&mut model_cards, &supports);
        deck::displacements(&mut model_cards, model, step);
        deck::loads(&mut model_cards, model, step);
        let mut temperatures = BTreeMap::new();
        for condition in &step.conditions {
            if let ConditionKind::UniformTemperature { temperature_k } = condition.kind {
                for node in condition_nodes(model, condition)? {
                    set_temperature(&mut temperatures, node, temperature_k)?;
                }
            }
        }
        if !temperatures.is_empty() {
            if !matches!(first.analysis, Analysis::Static { .. }) {
                return Err(SolveError::Unsupported(
                    "a stress step cannot override temperatures solved by the preceding heat step"
                        .into(),
                ));
            }
            model_cards.push_str("*TEMPERATURE\n");
            for (node, temperature) in temperatures {
                writeln!(model_cards, "{},{temperature:.12e}", node + 1).unwrap();
            }
        }
        model_cards.push_str("*NODE FILE\nU,RF,NT,RFL\n*EL FILE\nS\n");
    } else {
        model_cards.push_str("*NODE FILE\nNT,RFL\n*EL FILE\nHFL\n");
    }
    model_cards.push_str("*END STEP\n");
    deck::save(&model_cards, directory)
}

fn set_temperature(
    temperatures: &mut BTreeMap<usize, f64>,
    node: usize,
    new: f64,
) -> Result<(), SolveError> {
    if temperatures.insert(node, new).is_some_and(|old| old != new) {
        return Err(SolveError::InvalidCase(format!(
            "mesh node {} has conflicting temperatures",
            node + 1
        )));
    }
    Ok(())
}

fn heat_conditions(text: &mut String, model: &SolidModel, step: &Step) -> Result<(), SolveError> {
    let mut fixed_temperature = BTreeMap::new();
    for (index, condition) in step.conditions.iter().enumerate() {
        let amplitude = if !condition.history.is_empty() {
            format!(",AMPLITUDE=HEAT_HISTORY{index}")
        } else if matches!(step.analysis, Analysis::TransientHeat { .. }) {
            ",AMPLITUDE=HEAT_CONSTANT".into()
        } else {
            String::new()
        };
        match condition.kind {
            ConditionKind::Temperature { temperature_k } => {
                writeln!(text, "*BOUNDARY{amplitude}").unwrap();
                for node in condition_nodes(model, condition)? {
                    let signature = (temperature_k, condition.history.as_slice());
                    if fixed_temperature
                        .insert(node, signature)
                        .is_some_and(|old| old != signature)
                    {
                        return Err(SolveError::InvalidCase(format!(
                            "mesh node {} has conflicting temperature conditions",
                            node + 1
                        )));
                    }
                    writeln!(text, "{},11,11,{temperature_k:.12e}", node + 1).unwrap();
                }
            }
            ConditionKind::HeatFlux { heat_flux_w_m2 } => {
                writeln!(text, "*DFLUX{amplitude}").unwrap();
                for &(element, side) in &surface(model, condition)?.sides {
                    writeln!(text, "{},S{},{heat_flux_w_m2:.12e}", element + 1, side + 1).unwrap();
                }
            }
            ConditionKind::HeatSource { heat_source_w_m3 } => {
                writeln!(text, "*DFLUX{amplitude}").unwrap();
                let index = body_index(model, &condition.target)?;
                writeln!(text, "SECTION{index},BF,{heat_source_w_m3:.12e}").unwrap();
            }
            ConditionKind::Convection {
                film_coefficient_w_m2_k,
                ambient_temperature_k,
            } => {
                writeln!(text, "*FILM{amplitude}").unwrap();
                for &(element, side) in &surface(model, condition)?.sides {
                    writeln!(
                        text,
                        "{},F{},{ambient_temperature_k:.12e},{film_coefficient_w_m2_k:.12e}",
                        element + 1,
                        side + 1
                    )
                    .unwrap();
                }
            }
            ConditionKind::Adiabatic => {}
            other => {
                return Err(SolveError::Unsupported(format!(
                    "CalculiX conduction does not support {other:?}"
                )));
            }
        }
    }
    Ok(())
}

pub(super) fn body_index(model: &SolidModel, target: &Target) -> Result<usize, SolveError> {
    if let Target::Body(name) = target
        && let Some(index) = model
            .case
            .bodies()
            .iter()
            .position(|body| body.name == *name)
    {
        return Ok(index);
    }
    Err(SolveError::InvalidCase(
        "a thermal body load needs a body name".into(),
    ))
}

pub(super) fn condition_nodes(
    model: &SolidModel,
    condition: &Condition,
) -> Result<Vec<usize>, SolveError> {
    match &condition.target {
        Target::Region(name) => Ok(model
            .mesh
            .surface(name)?
            .measure
            .nodes
            .iter()
            .copied()
            .collect()),
        Target::Body(_) => Ok(body_nodes(model, body_index(model, &condition.target)?)),
    }
}

pub(super) fn surface<'a>(
    model: &'a SolidModel,
    condition: &Condition,
) -> Result<&'a SolidSurface, SolveError> {
    match &condition.target {
        Target::Region(name) => Ok(model.mesh.surface(name)?),
        Target::Body(_) => Err(SolveError::InvalidCase(
            "a thermal boundary condition needs a surface region".into(),
        )),
    }
}

pub(super) fn body_nodes(model: &SolidModel, index: usize) -> Vec<usize> {
    let mut nodes = model.bodies[index]
        .elements
        .iter()
        .flat_map(|&element| {
            (0..4).flat_map(move |side| side_nodes(&model.mesh.elements, element, side))
        })
        .collect::<Vec<_>>();
    nodes.sort_unstable();
    nodes.dedup();
    nodes
}
