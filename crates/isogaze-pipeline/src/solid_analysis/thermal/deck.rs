use super::super::{SolidModel, deck};
use crate::{
    SolveError,
    general::{Analysis, Condition, ConditionKind, Step, Target},
    solid_mesh::SolidSurface,
};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

const MAX_INCREMENTS: u32 = 100_000;

const SEQUENTIAL: &str = r#"
version=$(ccx -v 2>&1) || true
grep -Fxq 'This is Version 2.23' <<< "$version" || exit 78
cp /input/heat.inp /input/beam.inp .
TIMEFORMAT="isogaze_compute_seconds %R"
time {
    ccx -i heat
    awk '
        FNR == NR {
            if ($0 == "*NSET,NSET=_NODES,GENERATE") {
                getline
                split($0, nodes, ",")
                expected=nodes[2]
            }
            next
        }
        /^ temperatures for set _NODES / { selected=1; seen=0; delete vals; next }
        selected && NF == 0 { if (seen) selected=0; next }
        selected && NF == 2 && $1 ~ /^[0-9]+$/ && $2 ~ /^[-+0-9.Ee]+$/ {
            vals[$1] = $2
            seen++
            next
        }
        END {
            if (!expected || seen != expected) exit 1
            print "*TEMPERATURE"
            for (i = 1; i <= expected; i++) print i "," vals[i]
        }
    ' heat.inp heat.dat > temperature.inc
    ccx -i beam
}
"#;

pub(super) fn write(model: &SolidModel, directory: &Path) -> Result<&'static str, SolveError> {
    let first = &model.case.steps()[0];
    let base = model_cards(model)?;
    if let Some(stress) = model.case.steps().get(1) {
        if !matches!(
            first.analysis,
            Analysis::SteadyHeat | Analysis::TransientHeat { .. }
        ) || !matches!(stress.analysis, Analysis::Static { .. })
        {
            return Err(SolveError::Unsupported(
                "the CalculiX connector supports steady or transient conduction before a small static step"
                    .into(),
            ));
        }
        let mut heat = base.clone();
        write_heat(&mut heat, model, first)?;
        fs::write(directory.join("heat.inp"), heat)?;
        let mut mechanical = base;
        write_static(&mut mechanical, model, stress, true)?;
        deck::save(&mechanical, directory)?;
        return Ok(SEQUENTIAL);
    }
    let mut input = base;
    if matches!(first.analysis, Analysis::Static { .. }) {
        write_static(&mut input, model, first, false)?;
    } else {
        write_heat(&mut input, model, first)?;
    }
    deck::save(&input, directory)
}

fn model_cards(model: &SolidModel) -> Result<String, SolveError> {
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
    Ok(model_cards)
}

fn write_heat(input: &mut String, model: &SolidModel, step: &Step) -> Result<(), SolveError> {
    deck::node_sets(input, model, &[]);
    if let Analysis::TransientHeat {
        duration_s,
        time_step_s,
    } = step.analysis
    {
        if duration_s / time_step_s > f64::from(MAX_INCREMENTS) {
            return Err(SolveError::Unsupported(format!(
                "CalculiX heat transfer allows up to {MAX_INCREMENTS} increments"
            )));
        }
        writeln!(
            input,
            "*AMPLITUDE,NAME=HEAT_CONSTANT\n0,1,{duration_s:.12e},1"
        )
        .unwrap();
        for (index, condition) in step.conditions.iter().enumerate() {
            if !condition.history.is_empty() {
                writeln!(input, "*AMPLITUDE,NAME=HEAT_HISTORY{index}").unwrap();
                for point in &condition.history {
                    writeln!(input, "{:.12e},{:.12e}", point.time_s, point.factor).unwrap();
                }
            }
        }
    }
    writeln!(input, "*STEP,INC={MAX_INCREMENTS}").unwrap();
    match step.analysis {
        Analysis::SteadyHeat => input.push_str("*HEAT TRANSFER,STEADY STATE\n"),
        Analysis::TransientHeat {
            duration_s,
            time_step_s,
        } => {
            writeln!(
                input,
                "*HEAT TRANSFER,DIRECT\n{time_step_s:.12e},{duration_s:.12e}"
            )
            .unwrap();
        }
        _ => {
            return Err(SolveError::Unsupported(
                "the thermal connector needs a conduction step".into(),
            ));
        }
    }
    heat_conditions(input, model, step)?;
    input.push_str(
        "*NODE PRINT,NSET=_NODES\nNT,RFL\n*NODE FILE\nNT,RFL\n*EL FILE\nHFL\n*END STEP\n",
    );
    Ok(())
}

fn write_static(
    input: &mut String,
    model: &SolidModel,
    step: &Step,
    solved_heat: bool,
) -> Result<(), SolveError> {
    let supports = model.supports(step);
    deck::node_sets(input, model, &supports);
    input.push_str("*STEP\n*STATIC\n");
    deck::fixed(input, &supports);
    deck::displacements(input, model, step);
    deck::loads(input, model, step);
    let mut temperatures = BTreeMap::new();
    for condition in &step.conditions {
        if let ConditionKind::UniformTemperature { temperature_k } = condition.kind {
            for node in condition_nodes(model, condition)? {
                set_temperature(&mut temperatures, node, temperature_k)?;
            }
        }
    }
    if solved_heat {
        if !temperatures.is_empty() {
            return Err(SolveError::Unsupported(
                "a stress step cannot override temperatures solved by the preceding heat step"
                    .into(),
            ));
        }
        input.push_str("*INCLUDE,INPUT=temperature.inc\n");
    } else if !temperatures.is_empty() {
        input.push_str("*TEMPERATURE\n");
        for (node, temperature) in temperatures {
            writeln!(input, "{},{temperature:.12e}", node + 1).unwrap();
        }
    }
    input.push_str("*NODE FILE\nU,RF,NT\n*EL FILE\nS\n*END STEP\n");
    Ok(())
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
    let cells: Vec<_> = model.mesh.elements.iter().collect();
    let mut nodes: Vec<_> = model.bodies[index]
        .elements
        .iter()
        .flat_map(|&element| cells[element].iter().copied())
        .collect();
    nodes.sort_unstable();
    nodes.dedup();
    nodes
}
