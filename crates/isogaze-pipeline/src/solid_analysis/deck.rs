use super::SolidModel;
use crate::{
    EquationSolver, SolveError,
    calculix::{PRINTED_NODES, SCRIPT, write_mesh, write_set},
    general::{CalculixSettings, ConditionKind, Material, Step},
    geometry::*,
    solid::Support,
    solid_mesh::SolidSurface,
};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MaterialCards {
    pub(crate) density: bool,
}

pub(crate) fn save(deck: &str, root: &Path) -> Result<&'static str, SolveError> {
    fs::write(root.join("beam.inp"), deck)?;
    Ok(SCRIPT)
}

pub(crate) fn model(model: &SolidModel, cards: MaterialCards) -> String {
    model_with(model, cards, |_| None)
}

pub(crate) fn model_with(
    model: &SolidModel,
    cards: MaterialCards,
    more_cards: impl Fn(&Material) -> Option<String>,
) -> String {
    let mut deck = String::new();
    write_mesh(&mut deck, &model.mesh.points, &model.mesh.elements);
    for (index, body) in model.bodies.iter().enumerate() {
        write_set(
            &mut deck,
            &format!("*ELSET,ELSET=SECTION{index}"),
            &body.elements,
        );
        writeln!(deck, "*MATERIAL,NAME=MATERIAL{index}").unwrap();
        if let Some(law) = body.material.elastic {
            writeln!(
                deck,
                "*ELASTIC\n{:.10e},{:.10e}",
                law.young_modulus_pa, law.poisson_ratio
            )
            .unwrap();
        }
        if let Some(density) = body.material.density_kg_m3.filter(|_| cards.density) {
            writeln!(deck, "*DENSITY\n{density:.10e}").unwrap();
        }
        if let Some(more) = more_cards(&body.material) {
            deck.push_str(&more);
        }
        writeln!(
            deck,
            "*SOLID SECTION,ELSET=SECTION{index},MATERIAL=MATERIAL{index}"
        )
        .unwrap();
    }
    deck
}

pub(crate) fn node_sets(deck: &mut String, model: &SolidModel, supports: &[Support]) {
    for support in supports {
        write_set(
            deck,
            &format!("*NSET,NSET={}", support.name),
            &support.nodes,
        );
    }
    writeln!(
        deck,
        "*NSET,NSET={PRINTED_NODES},GENERATE\n1,{},1",
        model.mesh.points.len()
    )
    .unwrap();
}

pub(crate) fn fixed(deck: &mut String, supports: &[Support]) {
    if supports.is_empty() {
        return;
    }
    deck.push_str("*BOUNDARY\n");
    for support in supports {
        for axis in (0..3).filter(|&axis| support.axes[axis]) {
            writeln!(deck, "{},{},{}", support.name, axis + 1, axis + 1).unwrap();
        }
    }
}

pub(crate) fn equation_solver(model: &SolidModel) -> &'static str {
    match model.case.engine().calculix {
        None => "",
        Some(CalculixSettings {
            equation_solver: EquationSolver::Direct,
        }) => ",SOLVER=SPOOLES",
        Some(CalculixSettings {
            equation_solver: EquationSolver::Iterative,
        }) => ",SOLVER=ITERATIVE CHOLESKY",
    }
}

pub(crate) fn is_iterative(model: &SolidModel) -> bool {
    model
        .case
        .engine()
        .calculix
        .is_some_and(|settings| settings.equation_solver == EquationSolver::Iterative)
}

pub(crate) fn displacements(deck: &mut String, model: &SolidModel, step: &Step) {
    part_of_displacements(deck, model, step, 1.);
}

pub(crate) fn displacements_between(
    deck: &mut String,
    model: &SolidModel,
    before: Option<&Step>,
    step: &Step,
    part: f64,
) {
    let earlier: Vec<_> = before
        .into_iter()
        .flat_map(|before| moved_surfaces(model, before))
        .collect();
    let moved = moved_surfaces(model, step)
        .map(|(surface, target)| {
            let start = earlier
                .iter()
                .find(|(known, _)| known.name == surface.name)
                .map_or([None; 3], |(_, start)| *start);
            let value = std::array::from_fn(|axis| {
                let start = start[axis].unwrap_or(0.);
                target[axis].map(|target| start + part * (target - start))
            });
            (surface, value)
        })
        .collect();
    write_displacements(deck, moved);
}

fn moved_surfaces<'a>(
    model: &'a SolidModel,
    step: &'a Step,
) -> impl Iterator<Item = (&'a SolidSurface, [Option<f64>; 3])> {
    model
        .on_surfaces(step)
        .filter_map(|(surface, condition)| match condition.kind {
            ConditionKind::Displacement { displacement_m } => Some((surface, displacement_m)),
            _ => None,
        })
}

pub(crate) fn part_of_displacements(deck: &mut String, model: &SolidModel, step: &Step, part: f64) {
    let moved = moved_surfaces(model, step)
        .map(|(surface, target)| (surface, target.map(|value| value.map(|value| part * value))))
        .collect();
    write_displacements(deck, moved);
}

fn write_displacements(deck: &mut String, moved: Vec<(&SolidSurface, [Option<f64>; 3])>) {
    if moved.is_empty() {
        return;
    }
    deck.push_str("*BOUNDARY\n");
    for (surface, displacement) in moved {
        for (axis, value) in displacement.into_iter().enumerate() {
            if let Some(value) = value {
                for node in &surface.measure.nodes {
                    writeln!(
                        deck,
                        "{},{},{},{:.10e}",
                        node + 1,
                        axis + 1,
                        axis + 1,
                        value
                    )
                    .unwrap();
                }
            }
        }
    }
}

pub(crate) fn inertia_of_moving_base(deck: &mut String, model: &SolidModel, acceleration: Vector) {
    let Some([x, y, z]) = unit(acceleration) else {
        return;
    };
    deck.push_str("*DLOAD\n");
    for index in 0..model.bodies.len() {
        writeln!(
            deck,
            "SECTION{index},GRAV,{:.10e},{:.10e},{:.10e},{:.10e}",
            norm(acceleration),
            -x,
            -y,
            -z
        )
        .unwrap();
    }
}

pub(crate) fn nodal_loads(
    deck: &mut String,
    forces: &BTreeMap<usize, Vector>,
    stress_unit_pa: f64,
) {
    if !forces.is_empty() {
        deck.push_str("*CLOAD\n");
    }
    for (node, force) in forces {
        for (axis, component) in force.iter().enumerate() {
            if *component != 0. {
                let component = component / stress_unit_pa;
                writeln!(deck, "{},{},{component:.10e}", node + 1, axis + 1).unwrap();
            }
        }
    }
}

pub(crate) fn loads(deck: &mut String, model: &SolidModel, step: &Step) {
    scaled_loads(deck, model, step, 1.);
}

pub(crate) fn scaled_loads(
    deck: &mut String,
    model: &SolidModel,
    step: &Step,
    stress_unit_pa: f64,
) {
    nodal_loads(deck, &model.nodal_forces(step), stress_unit_pa);
    let pressures = model.pressures(step);
    if !pressures.is_empty() {
        deck.push_str("*DLOAD\n");
    }
    for pressed in pressures {
        for (element, side) in &pressed.surface.sides {
            writeln!(
                deck,
                "{},P{},{:.10e}",
                element + 1,
                side + 1,
                pressed.pressure_pa / stress_unit_pa
            )
            .unwrap();
        }
    }
}
