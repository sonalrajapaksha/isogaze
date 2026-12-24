use super::{
    super::{SolidModel, model::ModelBody},
    deck, frame_field,
};
use crate::{
    SolveError,
    faces::integrate,
    general::{Condition, ConditionKind, HistoryPoint, Step},
    geometry::{Vector, cross, dot, norm},
    mesh::tetrahedron_volume,
    solid_mesh::side_nodes,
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

#[derive(Default)]
struct AppliedHeat {
    nodal: BTreeMap<usize, f64>,
    net: f64,
    magnitude: f64,
}

impl BodyIntegrals {
    pub(super) fn new(model: &SolidModel) -> Self {
        let cells: Vec<_> = model.mesh.elements.iter().collect();
        let mut body_weights = Vec::new();
        let mut heat_capacity = vec![0.; model.mesh.points.len()];
        for body in &model.bodies {
            let capacity = volumetric_capacity(body);
            let mut weights = BTreeMap::new();
            for &element in &body.elements {
                let nodes = cells[element];
                let points = nodes
                    .iter()
                    .map(|&node| model.mesh.points[node])
                    .collect::<Vec<_>>();
                for (node, weight) in nodes.iter().zip(element_weights(&points, None)) {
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
        let mut seen = BTreeSet::new();
        let fixed = step
            .conditions
            .iter()
            .filter(|condition| matches!(condition.kind, ConditionKind::Temperature { .. }))
            .map(|condition| {
                Ok(deck::condition_nodes(model, condition)?
                    .into_iter()
                    .filter(|&node| seen.insert(node))
                    .collect::<Vec<_>>())
            })
            .collect::<Result<Vec<_>, SolveError>>()?;
        let fixed_capacity = if transient {
            prescribed_capacity(model, &seen)
        } else {
            BTreeMap::new()
        };
        let mut previous_sample = None;
        let mut initial_energy = None;
        let mut input = 0.;
        let mut scale = 0.;
        let mut energy_change = 0.;
        for frame in frames {
            let temperatures = frame_field(frame, &["NDTEMP", "TEMP"])?;
            let fluxes = (!fixed.is_empty())
                .then(|| frame_field(frame, &["RFL", "RFLUX"]))
                .transpose()?;
            let applied = self.applied_heat(model, step, temperatures, frame.time)?;
            let reaction = fixed.iter().map(|nodes| {
                nodes
                    .iter()
                    .map(|&node| {
                        fluxes
                            .and_then(|field| field.values.value_f64(node))
                            .unwrap_or(0.)
                            - applied.nodal.get(&node).copied().unwrap_or(0.)
                    })
                    .sum::<f64>()
            });
            let (net, magnitude) = reaction
                .fold((applied.net, applied.magnitude), |(net, scale), power| {
                    (net + power, scale + power.abs())
                });
            if !transient {
                return Ok((net.abs(), magnitude));
            }
            let held_energy = stored_heat(&fixed_capacity, temperatures);
            if let Some((previous_time, previous_held_energy)) =
                previous_sample.replace((frame.time, held_energy))
            {
                let step_s = frame.time - previous_time;
                let held_change: f64 = held_energy - previous_held_energy;
                input += net * step_s + held_change;
                scale += magnitude * step_s + held_change.abs();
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

    pub(super) fn boundary_power(
        &self,
        model: &SolidModel,
        step: &Step,
        condition: &Condition,
        frame: &FrdFrame,
        frames: &[FrdFrame],
    ) -> Result<f64, SolveError> {
        let temperature = frame_field(frame, &["NDTEMP", "TEMP"])?;
        let mut power = 0.;
        if matches!(condition.kind, ConditionKind::Temperature { .. }) {
            let flux = frame_field(frame, &["RFL", "RFLUX"])?;
            let applied = self.applied_heat(model, step, temperature, frame.time)?;
            let fixed = &deck::surface(model, condition)?.measure.nodes;
            for &node in fixed {
                power += flux.values.value_f64(node).unwrap_or(f64::NAN)
                    - applied.nodal.get(&node).copied().unwrap_or(0.);
            }
            if matches!(
                step.analysis,
                crate::general::Analysis::TransientHeat { .. }
            ) {
                let weights = prescribed_capacity(model, fixed);
                let (before_time, before_heat) = if let Some(before) =
                    frames.iter().rev().find(|sample| sample.time < frame.time)
                {
                    (
                        before.time,
                        stored_heat(&weights, frame_field(before, &["NDTEMP", "TEMP"])?),
                    )
                } else {
                    let mut initial = vec![0.; model.mesh.points.len()];
                    for (index, body) in model.case.bodies().iter().enumerate() {
                        let t = body.initial_temperature_k.ok_or_else(|| {
                            SolveError::InvalidCase(
                                "transient boundary power needs initial temperatures".into(),
                            )
                        })?;
                        for node in deck::body_nodes(model, index) {
                            initial[node] = t;
                        }
                    }
                    (
                        0.,
                        weights
                            .iter()
                            .map(|(&node, &weight)| weight * initial[node])
                            .sum(),
                    )
                };
                if frame.time <= before_time {
                    return Err(SolveError::Unsupported(
                        "transient boundary power needs a positive saved interval".into(),
                    ));
                }
                power +=
                    (stored_heat(&weights, temperature) - before_heat) / (frame.time - before_time);
            }
        } else {
            surface_heat(model, condition, temperature, frame.time, |_, heat| {
                power += heat
            })?;
        }
        Ok(power)
    }

    fn applied_heat(
        &self,
        model: &SolidModel,
        step: &Step,
        temperatures: &Field,
        time: f64,
    ) -> Result<AppliedHeat, SolveError> {
        let mut applied = AppliedHeat::default();
        for condition in &step.conditions {
            let mut net = 0.;
            let mut add = |node, load| {
                *applied.nodal.entry(node).or_default() += load;
                net += load;
            };
            match condition.kind {
                ConditionKind::HeatSource { heat_source_w_m3 } => {
                    let factor = load_factor(&condition.history, time);
                    for (&node, &weight) in
                        &self.body_weights[deck::body_index(model, &condition.target)?]
                    {
                        add(node, weight * heat_source_w_m3 * factor);
                    }
                }
                ConditionKind::HeatFlux { .. } | ConditionKind::Convection { .. } => {
                    surface_heat(model, condition, temperatures, time, &mut add)?;
                }
                _ => {}
            }
            applied.net += net;
            applied.magnitude += net.abs();
        }
        Ok(applied)
    }
}

fn surface_heat(
    model: &SolidModel,
    condition: &Condition,
    temperatures: &Field,
    time: f64,
    mut add: impl FnMut(usize, f64),
) -> Result<(), SolveError> {
    let surface = deck::surface(model, condition)?;
    let factor = load_factor(&condition.history, time);
    match condition.kind {
        ConditionKind::HeatFlux { heat_flux_w_m2 } => {
            for (&node, &share) in &surface.measure.node_share {
                add(node, surface.measure.area * share * heat_flux_w_m2 * factor);
            }
        }
        ConditionKind::Convection {
            film_coefficient_w_m2_k,
            ambient_temperature_k,
        } => {
            for &(element, side) in &surface.sides {
                let face = side_nodes(&model.mesh.elements, element, side);
                integrate(&model.mesh.points, &face, |point| {
                    let temperature = face
                        .iter()
                        .zip(point.shape)
                        .map(|(&node, shape)| {
                            temperatures.values.value_f64(node).unwrap_or(f64::NAN) * shape
                        })
                        .sum::<f64>();
                    let power = norm(point.area)
                        * film_coefficient_w_m2_k
                        * (ambient_temperature_k * factor - temperature);
                    for (&node, &shape) in face.iter().zip(point.shape) {
                        add(node, shape * power);
                    }
                });
            }
        }
        ConditionKind::Adiabatic => {}
        _ => {
            return Err(SolveError::Unsupported(
                "surface heat flow needs a heat flux, film, or prescribed temperature".into(),
            ));
        }
    }
    Ok(())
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

fn volumetric_capacity(body: &ModelBody) -> f64 {
    body.material
        .density_kg_m3
        .zip(
            body.material
                .thermal
                .and_then(|thermal| thermal.specific_heat_j_kg_k),
        )
        .map_or(0., |(density, heat)| density * heat)
}

fn stored_heat(weights: &BTreeMap<usize, f64>, temperature: &Field) -> f64 {
    weights
        .iter()
        .map(|(&node, &capacity)| capacity * temperature.values.value_f64(node).unwrap_or(f64::NAN))
        .sum()
}

fn prescribed_capacity(model: &SolidModel, prescribed: &BTreeSet<usize>) -> BTreeMap<usize, f64> {
    let mut capacity = BTreeMap::new();
    if prescribed.is_empty() {
        return capacity;
    }
    let cells: Vec<_> = model.mesh.elements.iter().collect();
    for body in &model.bodies {
        let coefficient = volumetric_capacity(body);
        for &element in &body.elements {
            let nodes = cells[element];
            if !nodes.iter().any(|node| prescribed.contains(node)) {
                continue;
            }
            let points = nodes
                .iter()
                .map(|&node| model.mesh.points[node])
                .collect::<Vec<_>>();
            let selected = nodes
                .iter()
                .map(|node| prescribed.contains(node))
                .collect::<Vec<_>>();
            for (&node, weight) in nodes.iter().zip(element_weights(&points, Some(&selected))) {
                *capacity.entry(node).or_default() += coefficient * weight;
            }
        }
    }
    capacity
}

fn element_weights(points: &[Vector], selected: Option<&[bool]>) -> Vec<f64> {
    let fraction = |shape: &[f64]| {
        selected.map_or(1., |selection| {
            shape
                .iter()
                .zip(selection)
                .filter_map(|(&shape, &included)| included.then_some(shape))
                .sum::<f64>()
        })
    };
    match points.len() {
        10 => {
            let volume = tetrahedron_volume([points[0], points[1], points[2], points[3]]).abs();
            let mut weights = vec![0.; 10];
            for vertex in 0..4 {
                let mut barycentric = [0.138_196_601_125_010_5; 4];
                barycentric[vertex] = 0.585_410_196_624_968_5;
                let [a, b, c, d] = barycentric;
                let shape = [
                    a * (2. * a - 1.),
                    b * (2. * b - 1.),
                    c * (2. * c - 1.),
                    d * (2. * d - 1.),
                    4. * a * b,
                    4. * b * c,
                    4. * c * a,
                    4. * a * d,
                    4. * b * d,
                    4. * c * d,
                ];
                let weight = 0.25 * volume * fraction(&shape);
                for (stored, basis) in weights.iter_mut().zip(shape) {
                    *stored += basis * weight;
                }
            }
            weights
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
                        let projection = selected.map_or(1., |selection| {
                            shapes
                                .iter()
                                .zip(selection)
                                .filter_map(|(&(value, _), &included)| included.then_some(value))
                                .sum::<f64>()
                        });
                        for (weight, (shape, _)) in weights.iter_mut().zip(shapes) {
                            *weight += shape * determinant * projection;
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

#[cfg(test)]
mod tests {
    use super::{HEX_NODES, element_weights};

    #[test]
    fn prescribed_face_stores_heat_from_adjacent_free_nodes() {
        let left = HEX_NODES.map(|node| node[0] == -1.);
        let capacity = element_weights(&HEX_NODES, Some(&left));
        let column = |x: f64| {
            HEX_NODES
                .iter()
                .zip(&capacity)
                .filter_map(|(node, &weight)| (node[0] == x).then_some(weight))
                .sum::<f64>()
        };
        assert!((column(-1.) - 8. / 9.).abs() < 1e-12);
        assert!((column(0.) - 8. / 9.).abs() < 1e-12);
        assert!((column(1.) + 4. / 9.).abs() < 1e-12);
    }
}
