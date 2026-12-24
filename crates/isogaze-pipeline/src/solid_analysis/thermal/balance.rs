use super::{super::SolidModel, deck, frame_field};
use crate::{
    SolveError,
    general::{ConditionKind, HistoryPoint, Step},
    geometry::{Vector, cross, dot},
    mesh::tetrahedron_volume,
};
use isogaze_core::{Field, formats::FrdFrame};
use std::collections::{BTreeMap, BTreeSet};

const GAUSS: f64 = 0.5773502691896258;
const HEX_NODES: [Vector; 20] = [
    [-1., -1., -1.],
    [1., -1., -1.],
    [1., 1., -1.],
    [-1., 1., -1.],
    [-1., -1., 1.],
    [1., -1., 1.],
    [1., 1., 1.],
    [-1., 1., 1.],
    [0., -1., -1.],
    [1., 0., -1.],
    [0., 1., -1.],
    [-1., 0., -1.],
    [0., -1., 1.],
    [1., 0., 1.],
    [0., 1., 1.],
    [-1., 0., 1.],
    [-1., -1., 0.],
    [1., -1., 0.],
    [1., 1., 0.],
    [-1., 1., 0.],
];

pub(super) struct BodyIntegrals {
    body_weights: Vec<BTreeMap<usize, f64>>,
    heat_capacity: Vec<f64>,
}

impl BodyIntegrals {
    pub(super) fn new(model: &SolidModel) -> Self {
        let cells: Vec<_> = model.mesh.elements.iter().collect();
        let mut body_weights = Vec::new();
        let mut heat_capacity = vec![0.; model.mesh.points.len()];
        for body in &model.bodies {
            let capacity = body
                .material
                .density_kg_m3
                .zip(
                    body.material
                        .thermal
                        .and_then(|thermal| thermal.specific_heat_j_kg_k),
                )
                .map_or(0., |(density, heat)| density * heat);
            let mut weights = BTreeMap::new();
            for &element in &body.elements {
                let nodes = cells[element];
                let points = nodes
                    .iter()
                    .map(|&node| model.mesh.points[node])
                    .collect::<Vec<_>>();
                for (node, weight) in nodes.iter().zip(element_weights(&points)) {
                    *weights.entry(*node).or_default() += weight;
                    heat_capacity[*node] += capacity * weight;
                }
            }
            body_weights.push(weights);
        }
        Self {
            body_weights,
            heat_capacity,
        }
    }

    pub(super) fn measure(
        &self,
        model: &SolidModel,
        step: &Step,
        frames: &[FrdFrame],
        transient: bool,
    ) -> Result<(f64, f64), SolveError> {
        let fixed = step
            .conditions
            .iter()
            .filter(|condition| matches!(condition.kind, ConditionKind::Temperature { .. }))
            .map(|condition| deck::condition_nodes(model, condition))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect::<BTreeSet<_>>();
        let free_volumes = self
            .body_weights
            .iter()
            .map(|weights| {
                weights
                    .iter()
                    .filter(|&(node, _)| !fixed.contains(node))
                    .map(|(_, weight)| weight)
                    .sum::<f64>()
            })
            .collect::<Vec<_>>();
        let mut previous_time = None;
        let mut initial_energy = None;
        let mut input = 0.;
        let mut scale = 0.;
        let mut energy_change = 0.;
        for frame in frames {
            let temperatures = frame_field(frame, &["NDTEMP", "TEMP"])?;
            let fluxes = (!fixed.is_empty())
                .then(|| frame_field(frame, &["RFL", "RFLUX"]))
                .transpose()?;
            let reaction = fixed.iter().map(|&node| {
                fluxes
                    .and_then(|field| field.values.value_f64(node))
                    .unwrap_or(0.)
            });
            let (mut net, mut magnitude) = reaction.fold((0., 0.), |(net, scale), power| {
                (net + power, scale + power.abs())
            });
            for condition in &step.conditions {
                let factor = load_factor(&condition.history, frame.time);
                let power = match condition.kind {
                    ConditionKind::HeatSource { heat_source_w_m3 } => {
                        free_volumes[deck::body_index(model, &condition.target)?]
                            * heat_source_w_m3
                            * factor
                    }
                    ConditionKind::HeatFlux { heat_flux_w_m2 } => {
                        let area = &deck::surface(model, condition)?.measure;
                        let free_fraction = area
                            .node_share
                            .iter()
                            .filter(|&(node, _)| !fixed.contains(node))
                            .map(|(_, weight)| weight)
                            .sum::<f64>();
                        area.area * free_fraction * heat_flux_w_m2 * factor
                    }
                    ConditionKind::Convection { .. } => {
                        surface_power(model, condition, temperatures, factor)?
                    }
                    _ => 0.,
                };
                net += power;
                magnitude += power.abs();
            }
            if !transient {
                return Ok((net.abs(), magnitude));
            }
            if let Some(previous) = previous_time.replace(frame.time) {
                let step_s = frame.time - previous;
                input += net * step_s;
                scale += magnitude * step_s;
            }
            let energy = self
                .heat_capacity
                .iter()
                .enumerate()
                .map(|(node, capacity)| {
                    capacity * temperatures.values.value_f64(node).unwrap_or(f64::NAN)
                })
                .sum::<f64>();
            let observed_start = *initial_energy.get_or_insert(energy);
            energy_change = energy - observed_start;
        }
        Ok((
            (input - energy_change).abs(),
            scale.max(energy_change.abs()),
        ))
    }
}

pub(super) fn surface_power(
    model: &SolidModel,
    condition: &crate::general::Condition,
    temperatures: &Field,
    factor: f64,
) -> Result<f64, SolveError> {
    let area = &deck::surface(model, condition)?.measure;
    Ok(match condition.kind {
        ConditionKind::HeatFlux { heat_flux_w_m2 } => area.area * heat_flux_w_m2 * factor,
        ConditionKind::Convection {
            film_coefficient_w_m2_k,
            ambient_temperature_k,
        } => {
            let mean = area
                .node_share
                .iter()
                .map(|(&node, &weight)| {
                    temperatures.values.value_f64(node).unwrap_or(f64::NAN) * weight
                })
                .sum::<f64>();
            area.area * film_coefficient_w_m2_k * (ambient_temperature_k * factor - mean)
        }
        ConditionKind::Adiabatic => 0.,
        _ => {
            return Err(SolveError::Unsupported(
                "surface heat flow needs a heat flux, film, or prescribed temperature".into(),
            ));
        }
    })
}

pub(super) fn load_factor(history: &[HistoryPoint], time_s: f64) -> f64 {
    let Some(first) = history.first() else {
        return 1.;
    };
    let mut before = first;
    for after in &history[1..] {
        if time_s <= after.time_s {
            let t = ((time_s - before.time_s) / (after.time_s - before.time_s)).clamp(0., 1.);
            return before.factor + (after.factor - before.factor) * t;
        }
        before = after;
    }
    before.factor
}

fn element_weights(points: &[Vector]) -> Vec<f64> {
    match points.len() {
        10 => {
            let volume = tetrahedron_volume([points[0], points[1], points[2], points[3]]).abs();
            (0..10)
                .map(|local| {
                    if local < 4 {
                        -volume / 20.
                    } else {
                        volume / 5.
                    }
                })
                .collect()
        }
        count => {
            let mut weights = vec![0.; count];
            for x in [-GAUSS, GAUSS] {
                for y in [-GAUSS, GAUSS] {
                    for z in [-GAUSS, GAUSS] {
                        let shapes = HEX_NODES[..count]
                            .iter()
                            .map(|&node| hex_shape(node, [x, y, z], count == 20))
                            .collect::<Vec<_>>();
                        let mut jacobian = [[0.; 3]; 3];
                        for (point, (_, gradient)) in points.iter().zip(&shapes) {
                            for (axis, row) in jacobian.iter_mut().enumerate() {
                                for (parameter, coefficient) in row.iter_mut().zip(gradient) {
                                    *parameter += point[axis] * coefficient;
                                }
                            }
                        }
                        let determinant = dot(jacobian[0], cross(jacobian[1], jacobian[2])).abs();
                        for (weight, (shape, _)) in weights.iter_mut().zip(shapes) {
                            *weight += shape * determinant;
                        }
                    }
                }
            }
            weights
        }
    }
}

fn hex_shape(node: Vector, position: Vector, quadratic: bool) -> (f64, Vector) {
    let factors: Vector = std::array::from_fn(|i| {
        if node[i] == 0. {
            1. - position[i].powi(2)
        } else {
            1. + node[i] * position[i]
        }
    });
    let derivatives: Vector = std::array::from_fn(|i| {
        if node[i] == 0. {
            -2. * position[i]
        } else {
            node[i]
        }
    });
    let corner = !node.contains(&0.);
    let factor = if corner && quadratic {
        dot(node, position) - 2.
    } else {
        1.
    };
    let normalization = if corner { 0.125 } else { 0.25 };
    let product = factors.into_iter().product::<f64>();
    let gradient = std::array::from_fn(|i| {
        let product_derivative = derivatives[i] * factors[(i + 1) % 3] * factors[(i + 2) % 3];
        let factor_derivative = if corner && quadratic { node[i] } else { 0. };
        normalization * (product_derivative * factor + product * factor_derivative)
    });
    (normalization * product * factor, gradient)
}
