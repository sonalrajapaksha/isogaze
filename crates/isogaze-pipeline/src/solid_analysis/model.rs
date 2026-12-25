use super::result_size::{StoredFields, require_room};
use crate::{
    CaseError, GeneralCase, MeshQuality, SolveError, calculix,
    general::{Condition, ConditionKind, Material, Step, Target},
    geometry::*,
    solid::{Support, extent, require_supported_bodies},
    solid_mesh::{SolidMesh, SolidSurface},
    verification::element_limits,
};
use isogaze_verify::{FeaMeshLimits, FeaMeshQuality, MeshFailure, analysis::MomentBalance};
use std::collections::BTreeMap;

const SMALLEST_LEVER: f64 = 1e-4;

#[derive(Debug, Clone)]
pub(crate) struct ModelBody {
    pub(crate) material: Material,
    pub(crate) elements: Vec<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct SolidModel {
    pub(crate) case: GeneralCase,
    pub(crate) mesh: SolidMesh,
    pub(crate) bodies: Vec<ModelBody>,
}

pub(crate) struct PressedSurface<'a> {
    pub(crate) surface: &'a SolidSurface,
    pub(crate) pressure_pa: f64,
}

impl SolidModel {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Self {
        let bodies = case
            .bodies()
            .iter()
            .map(|body| ModelBody {
                material: case.material_of(body).clone(),
                elements: mesh
                    .volumes
                    .iter()
                    .filter(|(name, _)| body.regions.contains(name))
                    .flat_map(|(_, elements)| elements.iter().copied())
                    .collect(),
            })
            .collect();
        Self {
            case: case.clone(),
            mesh,
            bodies,
        }
    }

    pub(crate) fn elastic_of_cells(&self) -> impl Fn(usize) -> (f64, f64) {
        let mut found = vec![(1., 0.3); self.mesh.elements.len()];
        for body in &self.bodies {
            if let Some(elastic) = &body.material.elastic {
                for &element in &body.elements {
                    found[element] = (elastic.young_modulus_pa, elastic.poisson_ratio);
                }
            }
        }
        move |cell| found[cell]
    }

    pub(crate) fn on_surfaces<'a>(
        &'a self,
        step: &'a Step,
    ) -> impl Iterator<Item = (&'a SolidSurface, &'a Condition)> {
        step.conditions
            .iter()
            .filter_map(|condition| match &condition.target {
                Target::Region(name) => Some((
                    self.mesh
                        .surface(name)
                        .expect("the regions of a connected case are in the mesh"),
                    condition,
                )),
                Target::Body(_) => None,
            })
    }

    pub(crate) fn supports(&self, step: &Step) -> Vec<Support> {
        self.on_surfaces(step)
            .filter_map(|(surface, condition)| match condition.kind {
                ConditionKind::Fixed { axes } => Some(Support {
                    name: surface.name.to_string(),
                    nodes: surface.measure.nodes.iter().copied().collect(),
                    axes,
                }),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn held(&self, step: &Step) -> Vec<Support> {
        let mut held = self.supports(step);
        held.extend(self.on_surfaces(step).filter_map(
            |(surface, condition)| match condition.kind {
                ConditionKind::Displacement { displacement_m } => Some(Support {
                    name: surface.name.to_string(),
                    nodes: surface.measure.nodes.iter().copied().collect(),
                    axes: displacement_m.map(|value| value.is_some()),
                }),
                _ => None,
            },
        ));
        held
    }

    pub(crate) fn require_held_bodies(&self, step: &Step) -> Result<(), CaseError> {
        require_supported_bodies(&self.mesh.points, &self.mesh.elements, &self.held(step))
    }

    pub(crate) fn held_axes(&self, step: &Step) -> BTreeMap<usize, [bool; 3]> {
        let mut nodes = BTreeMap::new();
        for support in self.held(step) {
            for node in support.nodes {
                let held = nodes.entry(node).or_insert([false; 3]);
                *held = std::array::from_fn(|axis| held[axis] || support.axes[axis]);
            }
        }
        nodes
    }

    pub(crate) fn nodal_forces(&self, step: &Step) -> BTreeMap<usize, Vector> {
        let mut forces: BTreeMap<usize, Vector> = BTreeMap::new();
        for (surface, condition) in self.on_surfaces(step) {
            let spread: BTreeMap<usize, Vector> = match condition.kind {
                ConditionKind::SurfaceForce { force_n } => surface
                    .measure
                    .node_share
                    .iter()
                    .map(|(&node, &share)| (node, scale(force_n, share)))
                    .collect(),
                ConditionKind::Moment { vector_n_m } => {
                    surface.measure.moment_forces(&self.mesh.points, vector_n_m)
                }
                _ => continue,
            };
            for (node, force) in spread {
                let total = forces.entry(node).or_default();
                *total = add(*total, force);
            }
        }
        forces
    }

    pub(crate) fn pressures<'a>(&'a self, step: &'a Step) -> Vec<PressedSurface<'a>> {
        self.on_surfaces(step)
            .filter_map(|(surface, condition)| match condition.kind {
                ConditionKind::Pressure { pressure_pa } => Some(PressedSurface {
                    surface,
                    pressure_pa,
                }),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn applied_loads(&self, step: &Step) -> BTreeMap<usize, Vector> {
        let mut loads = self.nodal_forces(step);
        for pressed in self.pressures(step) {
            for (&node, &area) in &pressed.surface.measure.node_outward_area {
                let total = loads.entry(node).or_default();
                *total = add(*total, scale(area, -pressed.pressure_pa));
            }
        }
        loads
    }

    pub(crate) fn largest_region_force(
        &self,
        step: &Step,
        reaction: impl Fn(usize) -> Vector,
    ) -> f64 {
        self.on_surfaces(step)
            .map(|(surface, condition)| match condition.kind {
                ConditionKind::SurfaceForce { force_n } => norm(force_n),
                ConditionKind::Moment { vector_n_m } => {
                    let forces = surface.measure.moment_forces(&self.mesh.points, vector_n_m);
                    0.5 * forces.values().map(|&force| norm(force)).sum::<f64>()
                }
                ConditionKind::Pressure { pressure_pa } => {
                    norm(scale(surface.measure.outward_area, pressure_pa))
                }
                ConditionKind::Fixed { .. } | ConditionKind::Displacement { .. } => norm(
                    surface
                        .measure
                        .nodes
                        .iter()
                        .fold([0.; 3], |sum, &node| add(sum, reaction(node))),
                ),
                _ => 0.,
            })
            .fold(0., f64::max)
    }

    pub(crate) fn moment_balance(
        &self,
        shape: &[Vector],
        applied: &BTreeMap<usize, Vector>,
        reaction: &BTreeMap<usize, Vector>,
        force_scale_n: f64,
    ) -> MomentBalance {
        let middle = scale(
            reaction
                .keys()
                .fold([0.; 3], |sum, &node| add(sum, shape[node])),
            1. / reaction.len().max(1) as f64,
        );
        let moment = |forces: &BTreeMap<usize, Vector>| {
            forces.iter().fold([0.; 3], |sum, (&node, &force)| {
                add(sum, cross(subtract(shape[node], middle), force))
            })
        };
        let is_loaded = applied.values().flatten().any(|&force| force != 0.);
        let between_supports = if is_loaded {
            0.
        } else {
            0.5 * reaction
                .iter()
                .map(|(&node, &force)| norm(cross(subtract(shape[node], middle), force)))
                .sum::<f64>()
        };
        MomentBalance {
            applied_n_m: moment(applied),
            reaction_n_m: moment(reaction),
            smallest_scale_n_m: between_supports
                .max(SMALLEST_LEVER * self.extent_m() * force_scale_n),
        }
    }

    pub(crate) fn element_masses(&self) -> Vec<f64> {
        let mut masses = self.mesh.element_volumes();
        for body in &self.bodies {
            let density = body.material.density_kg_m3.unwrap_or(f64::NAN);
            for &element in &body.elements {
                masses[element] *= density;
            }
        }
        masses
    }

    pub(crate) fn require_storable_result(
        &self,
        fields: StoredFields,
        limit: u64,
    ) -> Result<(), SolveError> {
        let steps = self.case.steps();
        let stored = if fields.mode_shapes > 0 {
            0
        } else {
            steps.len() - 1
        };
        let held = self.held_axes(&steps[stored]);
        require_room(
            &self.mesh.points,
            &self.mesh.elements,
            held.values(),
            fields,
            limit,
        )
    }

    pub(crate) fn largest_in_bodies(&self, value: impl Fn(usize) -> f64) -> BTreeMap<String, f64> {
        let elements: Vec<_> = self.mesh.elements.iter().collect();
        self.case
            .bodies()
            .iter()
            .zip(&self.bodies)
            .map(|(body, parts)| {
                let largest = parts
                    .elements
                    .iter()
                    .flat_map(|&element| elements[element])
                    .map(|&node| value(node))
                    .fold(0., f64::max);
                (body.name.to_string(), largest)
            })
            .collect()
    }

    pub(crate) fn volume_above_strength(&self, stress_pa: impl Fn(usize) -> f64) -> Option<f64> {
        let volumes = self.mesh.element_volumes();
        let elements: Vec<_> = self.mesh.elements.iter().collect();
        let mut above = 0.;
        let mut compared = 0.;
        for body in &self.bodies {
            let Some(strength) = body.material.origin.as_ref().and_then(|o| o.strength_pa) else {
                continue;
            };
            for &element in &body.elements {
                let nodes = elements[element];
                let mean =
                    nodes.iter().map(|&node| stress_pa(node)).sum::<f64>() / nodes.len() as f64;
                compared += volumes[element];
                if mean.is_nan() || mean > strength {
                    above += volumes[element];
                }
            }
        }
        (compared > 0.).then(|| above / compared)
    }

    pub(crate) fn wave_crossing_hz(&self) -> f64 {
        let slowest = self
            .bodies
            .iter()
            .filter_map(|body| {
                let law = body.material.elastic?;
                Some((law.young_modulus_pa / body.material.density_kg_m3?).sqrt())
            })
            .fold(f64::INFINITY, f64::min);
        slowest / self.extent_m()
    }

    pub(crate) fn extent_m(&self) -> f64 {
        extent(&self.mesh.points)
    }

    pub(crate) fn quality(&self) -> Option<FeaMeshQuality> {
        calculix::mesh_quality(&self.mesh.points, &self.mesh.elements)
    }

    pub(crate) fn mesh_quality(&self) -> Option<MeshQuality> {
        self.quality().map(MeshQuality::Calculix)
    }

    pub(crate) fn mesh_limits(&self) -> FeaMeshLimits {
        element_limits(&self.mesh.elements)
    }

    pub(crate) fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.quality()
            .map(|quality| self.mesh_limits().failures(&quality))
            .unwrap_or_default()
    }
}
