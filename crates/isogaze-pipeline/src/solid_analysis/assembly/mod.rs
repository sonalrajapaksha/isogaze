mod cards;
mod gap;
mod read;

pub(crate) use cards::BoltPhase;
pub(crate) use read::{AssemblyState, Printed, StepForces, output};

use super::{SolidModel, shape::Shape};
use crate::{
    CaseError,
    faces::SurfaceMeasure,
    general::{Bolt, BoltModel, Contact, DisplacementTheory, Joint, JointMotion},
    geometry::*,
    solid::{Support, bodies_joined_by_faces, extent, supports_hold},
    solid_mesh::{SolidMesh, side_nodes},
};
use gap::{Opposite, Sides, deepest_overlap, gaps_of_side, node_normals, side_normal};
use std::collections::{BTreeMap, BTreeSet};

const BONDED_PENALTY_PER_ELEMENT: f64 = 100.;
const CONTACT_PENALTY_PER_ELEMENT: f64 = 30.;
const BONDED_SHEAR_TO_NORMAL: f64 = 0.5;
const STICK_TO_NORMAL: f64 = 0.05;
const BONDED_REACH: f64 = 0.25;
const LARGEST_SHIFT: f64 = 0.5;
const GROUND_STIFFNESS: f64 = 1e-7;
const FLAT_CUT: f64 = 1e-3;

#[derive(Debug, Clone)]
pub(crate) struct Part {
    pub(crate) name: String,
    pub(crate) nodes: BTreeSet<usize>,
    skin: Sides,
}

#[derive(Debug, Clone)]
pub(crate) struct Pair {
    pub(crate) contact: Contact,
    slave: Sides,
    master: Sides,
    slave_is_first: bool,
    parts: [usize; 2],
    edge_m: f64,
    stiffness: f64,
    initial_overlap_m: f64,
    seated: BTreeMap<usize, Vector>,
}

#[derive(Debug, Clone)]
enum BoltSetup {
    Cut {
        bolt: Bolt,
        sides: Sides,
        normal: Vector,
        area_m2: f64,
        control: usize,
    },
    Bar {
        bolt: Bolt,
        seats: [BTreeMap<usize, f64>; 2],
        parts: [usize; 2],
        axis: Vector,
        area_m2: f64,
        stiffness: f64,
        stretch: usize,
        control: usize,
    },
}

impl BoltSetup {
    fn bolt(&self) -> &Bolt {
        match self {
            Self::Cut { bolt, .. } | Self::Bar { bolt, .. } => bolt,
        }
    }

    fn control(&self) -> usize {
        match self {
            Self::Cut { control, .. } | Self::Bar { control, .. } => *control,
        }
    }

    fn area_m2(&self) -> f64 {
        match self {
            Self::Cut { area_m2, .. } | Self::Bar { area_m2, .. } => *area_m2,
        }
    }
}

#[derive(Debug, Clone)]
struct JointSetup {
    joint: Joint,
    nodes: [Vec<usize>; 2],
    parts: [usize; 2],
    first_control: usize,
}

#[derive(Debug, Clone)]
struct Ground {
    part: usize,
    nodes: Vec<usize>,
    axes: [bool; 3],
    stiffness: f64,
}

#[derive(Debug, Clone)]
pub(crate) struct Assembly {
    parts: Vec<Part>,
    pairs: Vec<Pair>,
    bolts: Vec<BoltSetup>,
    joints: Vec<JointSetup>,
    grounds: Vec<Ground>,
    controls: Vec<Vector>,
    mesh_nodes: usize,
}

fn unsuitable(region: impl ToString, detail: impl Into<String>) -> CaseError {
    CaseError::UnsuitableRegion {
        region: region.to_string(),
        detail: detail.into(),
    }
}

fn nodes_of(mesh: &SolidMesh, sides: &Sides) -> BTreeSet<usize> {
    sides
        .iter()
        .flat_map(|&(element, side)| side_nodes(&mesh.elements, element, side))
        .collect()
}

fn measure_of(mesh: &SolidMesh, sides: &Sides) -> SurfaceMeasure {
    let faces: Vec<_> = sides
        .iter()
        .map(|&(element, side)| side_nodes(&mesh.elements, element, side))
        .collect();
    SurfaceMeasure::of(&mesh.points, &faces)
}

fn all_sides(
    mesh: &SolidMesh,
    elements: impl Iterator<Item = usize>,
) -> Vec<(Vec<usize>, (usize, usize))> {
    let count = mesh.sides_per_element();
    elements
        .flat_map(|element| (0..count).map(move |side| (element, side)))
        .map(|(element, side)| {
            let mut nodes = side_nodes(&mesh.elements, element, side);
            nodes.sort_unstable();
            (nodes, (element, side))
        })
        .collect()
}

fn parts_of(model: &SolidModel) -> Vec<Part> {
    let mesh = &model.mesh;
    let groups = bodies_joined_by_faces(&mesh.elements);
    let mut part_of = vec![0; mesh.points.len()];
    for (part, nodes) in groups.iter().enumerate() {
        for &node in nodes {
            part_of[node] = part;
        }
    }
    let first_nodes: Vec<usize> = mesh.elements.iter().map(|element| element[0]).collect();
    let mut open: BTreeMap<Vec<usize>, (usize, usize)> = BTreeMap::new();
    for (nodes, side) in all_sides(mesh, 0..mesh.elements.len()) {
        if open.remove(&nodes).is_none() {
            open.insert(nodes, side);
        }
    }
    let mut skins = vec![Sides::new(); groups.len()];
    for side in open.into_values() {
        skins[part_of[first_nodes[side.0]]].push(side);
    }
    let mut names = vec![Vec::new(); groups.len()];
    for (body, parts) in model.case.bodies().iter().zip(&model.bodies) {
        let found: BTreeSet<usize> = parts
            .elements
            .iter()
            .map(|&element| part_of[first_nodes[element]])
            .collect();
        for part in found {
            names[part].push(body.name.to_string());
        }
    }
    groups
        .into_iter()
        .zip(skins)
        .zip(names)
        .map(|((nodes, skin), names)| Part {
            name: names.join(" and "),
            nodes,
            skin,
        })
        .collect()
}

impl Assembly {
    pub(crate) fn new(model: &SolidModel) -> Result<Self, CaseError> {
        let mut assembly = Self {
            parts: parts_of(model),
            pairs: Vec::new(),
            bolts: Vec::new(),
            joints: Vec::new(),
            grounds: Vec::new(),
            controls: Vec::new(),
            mesh_nodes: model.mesh.points.len(),
        };
        for contact in model.case.contacts() {
            let pair = assembly.pair(model, contact)?;
            assembly.pairs.push(pair);
        }
        for bolt in model.case.bolts() {
            let setup = assembly.bolt(model, bolt)?;
            assembly.bolts.push(setup);
        }
        for joint in model.case.joints() {
            let setup = assembly.joint(model, joint)?;
            assembly.joints.push(setup);
        }
        assembly.require_free_joint_surfaces(model)?;
        assembly.hold_loose_parts(model)?;
        Ok(assembly)
    }

    fn part_at(&self, node: usize) -> usize {
        self.parts
            .iter()
            .position(|part| part.nodes.contains(&node))
            .expect("each node of a surface belongs to a part")
    }

    fn control(&mut self, place: Vector) -> usize {
        self.controls.push(place);
        self.mesh_nodes + self.controls.len() - 1
    }

    fn sides_of<'a>(
        &self,
        model: &'a SolidModel,
        body: &crate::RegionName,
        surface: &crate::RegionName,
    ) -> Result<&'a crate::solid_mesh::SolidSurface, CaseError> {
        let found = model.mesh.surface(surface)?;
        if found.sides.is_empty() {
            return Err(unsuitable(
                surface,
                "a contact, bolt or joint needs a face, and this region is a line",
            ));
        }
        let index = model
            .case
            .bodies()
            .iter()
            .position(|known| known.name == *body)
            .expect("a parsed interaction names known bodies");
        let elements: BTreeSet<usize> = model.bodies[index].elements.iter().copied().collect();
        if !found
            .sides
            .iter()
            .all(|(element, _)| elements.contains(element))
        {
            return Err(unsuitable(
                surface,
                format!("it does not belong to body {body}, which the interaction names for it"),
            ));
        }
        Ok(found)
    }

    fn pair(&self, model: &SolidModel, contact: &Contact) -> Result<Pair, CaseError> {
        if contact.bodies.len() != contact.surfaces.len() {
            return Err(CaseError::InvalidStep {
                step: format!("contact {}", contact.name),
                detail: "contact must pair each surface with its body".into(),
            });
        }
        let mesh = &model.mesh;
        let surfaces = contact
            .bodies
            .iter()
            .zip(&contact.surfaces)
            .map(|(body, surface)| self.sides_of(model, body, surface))
            .collect::<Result<Vec<_>, _>>()?;
        let edge = |sides: &Sides| (measure_of(mesh, sides).area / sides.len() as f64).sqrt();
        let (slave, master, slave_is_first) = match surfaces[..] {
            [only] => {
                let [one, other] = halves(mesh, &only.sides).ok_or_else(|| {
                    unsuitable(
                        &only.name,
                        "it does not face itself, so it cannot touch itself. Name both sides of the gap as one region",
                    )
                })?;
                (one, other, true)
            }
            [first, second] => {
                let first_is_finer = edge(&first.sides) <= edge(&second.sides) * (1. + 1e-9);
                if first_is_finer {
                    (first.sides.clone(), second.sides.clone(), true)
                } else {
                    (second.sides.clone(), first.sides.clone(), false)
                }
            }
            _ => unreachable!("a parsed contact has one or two surfaces"),
        };
        let edge_m = edge(&slave);
        let opposite = Opposite::new(mesh, &mesh.points, &master);
        let gaps: Vec<Vec<Option<f64>>> = slave
            .iter()
            .map(|&side| gaps_of_side(mesh, &mesh.points, side, &opposite))
            .collect();
        let smallest =
            gaps.iter()
                .flatten()
                .flatten()
                .copied()
                .fold(f64::INFINITY, |least, gap| {
                    if gap.abs() < f64::abs(least) {
                        gap
                    } else {
                        least
                    }
                });
        let slave = if contact.is_bonded() {
            let reach = BONDED_REACH * edge_m;
            let near: Sides = slave
                .iter()
                .zip(&gaps)
                .filter(|(_, gaps)| gaps.iter().flatten().any(|gap| gap.abs() <= reach))
                .map(|(&side, _)| side)
                .collect();
            if near.is_empty() {
                return Err(CaseError::InvalidStep {
                    step: format!("contact {}", contact.name),
                    detail: if smallest.is_finite() {
                        format!(
                            "the surfaces are {smallest:.3e} m apart, so they cannot be bonded. A bond closes a gap of at most a quarter of an element, here {reach:.3e} m. Correct the place of the parts, or describe the gap as contact"
                        )
                    } else {
                        "the surfaces do not face each other, so they cannot be bonded. Check that the interaction names the right regions".into()
                    },
                });
            }
            near
        } else {
            slave
        };
        let normals = node_normals(mesh, &mesh.points, &slave);
        let seated = match contact.clearance_m {
            _ if contact.is_bonded() => {
                let reach = BONDED_REACH * edge_m;
                normals
                    .iter()
                    .filter_map(|(&node, &normal)| {
                        let gap = opposite.gap(mesh.points[node], Some(normal))?;
                        (gap.abs() <= reach).then(|| (node, scale(normal, gap)))
                    })
                    .collect()
            }
            Some(clearance) => {
                let shift = smallest - clearance;
                let reach = LARGEST_SHIFT * edge_m;
                if shift.is_nan() || shift.abs() > reach {
                    return Err(CaseError::InvalidStep {
                        step: format!("contact {}", contact.name),
                        detail: if smallest.is_finite() {
                            format!(
                                "the surfaces are {smallest:.3e} m apart in the mesh and clearance_m is {clearance:.3e} m. The difference may be at most half an element, here {reach:.3e} m, because the program moves one surface by it. Correct the place of the parts"
                            )
                        } else {
                            "the surfaces do not face each other, so clearance_m has no meaning. Check that the interaction names the right regions".into()
                        },
                    });
                }
                normals
                    .iter()
                    .map(|(&node, &normal)| (node, scale(normal, shift)))
                    .collect()
            }
            None => BTreeMap::new(),
        };
        let penalty = if contact.is_bonded() {
            BONDED_PENALTY_PER_ELEMENT
        } else {
            CONTACT_PENALTY_PER_ELEMENT
        };
        let stiffness_of = model.elastic_of_cells();
        let softest = slave
            .iter()
            .chain(&master)
            .map(|&(element, _)| stiffness_of(element).0)
            .fold(f64::INFINITY, f64::min);
        let part =
            |sides: &Sides| self.part_at(side_nodes(&mesh.elements, sides[0].0, sides[0].1)[0]);
        let deepest = gaps
            .iter()
            .flatten()
            .flatten()
            .fold(0., |deepest, gap| f64::max(deepest, -gap));
        Ok(Pair {
            contact: contact.clone(),
            parts: [part(&slave), part(&master)],
            slave,
            master,
            slave_is_first,
            edge_m,
            stiffness: penalty * softest / edge_m,
            initial_overlap_m: deepest,
            seated,
        })
    }

    fn bolt(&mut self, model: &SolidModel, bolt: &Bolt) -> Result<BoltSetup, CaseError> {
        match &bolt.model {
            BoltModel::Detailed => self.cut(model, bolt),
            BoltModel::Simple {
                surfaces,
                material,
                stress_area_m2,
            } => {
                let [head, nut] =
                    [0, 1].map(|at| self.sides_of(model, &bolt.bodies[at], &surfaces[at]));
                let (head, nut) = (head?, nut?);
                if is_large(model) {
                    return Err(CaseError::UnsupportedAnalysis(format!(
                        "the simple bolt {} in a step with large displacement, because its direction is fixed. Use a detailed bolt. This combination",
                        bolt.name
                    )));
                }
                let span = subtract(nut.measure.centroid, head.measure.centroid);
                let length = norm(span);
                let axis = unit(span).ok_or_else(|| {
                    unsuitable(
                        &head.name,
                        "the two seats of the bolt are at the same place",
                    )
                })?;
                let modulus = model
                    .case
                    .materials()
                    .iter()
                    .find(|known| known.name == *material)
                    .and_then(|known| known.elastic)
                    .expect("a parsed bolt has an elastic material")
                    .young_modulus_pa;
                let parts = [head, nut].map(|seat| {
                    self.part_at(*seat.measure.nodes.first().expect("a face has nodes"))
                });
                let seats = [head, nut].map(|seat| seat.measure.node_share.clone());
                let stretch = self.control(head.measure.centroid);
                Ok(BoltSetup::Bar {
                    bolt: bolt.clone(),
                    seats,
                    parts,
                    axis,
                    area_m2: *stress_area_m2,
                    stiffness: modulus * stress_area_m2 / length,
                    stretch,
                    control: self.control(nut.measure.centroid),
                })
            }
        }
    }

    fn cut(&mut self, model: &SolidModel, bolt: &Bolt) -> Result<BoltSetup, CaseError> {
        let mesh = &model.mesh;
        let sides = |name: &crate::RegionName| {
            let index = model
                .case
                .bodies()
                .iter()
                .position(|body| body.name == *name)
                .expect("a parsed bolt names known bodies");
            all_sides(mesh, model.bodies[index].elements.iter().copied())
        };
        let other: BTreeSet<Vec<usize>> = sides(&bolt.bodies[1])
            .into_iter()
            .map(|(nodes, _)| nodes)
            .collect();
        let shared: Sides = sides(&bolt.bodies[0])
            .into_iter()
            .filter(|(nodes, _)| other.contains(nodes))
            .map(|(_, side)| side)
            .collect();
        let invalid = |detail: String| CaseError::InvalidStep {
            step: format!("bolt {}", bolt.name),
            detail,
        };
        if shared.is_empty() {
            return Err(invalid(format!(
                "bodies {} and {} do not share a face of the mesh. Split the shank of the bolt into two bodies that share the mesh at the cut",
                bolt.bodies[0], bolt.bodies[1]
            )));
        }
        let measure = measure_of(mesh, &shared);
        let normal = unit(measure.outward_area)
            .filter(|_| norm(measure.outward_area) >= (1. - FLAT_CUT) * measure.area)
            .ok_or_else(|| invalid("the cut through the shank is not flat".into()))?;
        Ok(BoltSetup::Cut {
            bolt: bolt.clone(),
            sides: shared,
            normal,
            area_m2: measure.area,
            control: self.control(measure.centroid),
        })
    }

    fn joint(&mut self, model: &SolidModel, joint: &Joint) -> Result<JointSetup, CaseError> {
        let [first, second] =
            [0, 1].map(|at| self.sides_of(model, &joint.bodies[at], &joint.surfaces[at]));
        let surfaces = [first?, second?];
        if is_large(model) && joint.motion != JointMotion::RigidLink {
            return Err(CaseError::UnsupportedAnalysis(format!(
                "the hinge or slider {} in a step with large displacement, because its axis is fixed. Model the pin as a part with contact. This combination",
                joint.name
            )));
        }
        let place = match joint.motion {
            JointMotion::Hinge { point_m, .. } => point_m,
            _ => midpoint(surfaces[0].measure.centroid, surfaces[1].measure.centroid),
        };
        let first_control = self.control(place);
        for _ in 1..4 {
            self.control(place);
        }
        Ok(JointSetup {
            joint: joint.clone(),
            nodes: surfaces.map(|surface| surface.measure.nodes.iter().copied().collect()),
            parts: surfaces.map(|surface| {
                self.part_at(*surface.measure.nodes.first().expect("a face has nodes"))
            }),
            first_control,
        })
    }

    fn require_free_joint_surfaces(&self, model: &SolidModel) -> Result<(), CaseError> {
        let mut taken: BTreeSet<usize> = model
            .case
            .steps()
            .iter()
            .flat_map(|step| model.held_axes(step).into_keys())
            .collect();
        for pair in &self.pairs {
            taken.extend(nodes_of(&model.mesh, &pair.slave));
        }
        for joint in &self.joints {
            for (nodes, surface) in joint.nodes.iter().zip(&joint.joint.surfaces) {
                if nodes.iter().any(|node| taken.contains(node)) {
                    return Err(unsuitable(
                        surface,
                        format!(
                            "joint {} keeps it rigid, and a support, a contact or another joint holds some of its nodes already. Give the joint a face of its own",
                            joint.joint.name
                        ),
                    ));
                }
                taken.extend(nodes);
            }
        }
        Ok(())
    }

    fn links(&self) -> impl Iterator<Item = ([usize; 2], bool)> {
        let contacts = self
            .pairs
            .iter()
            .map(|pair| (pair.parts, pair.contact.is_bonded()));
        let joints = self
            .joints
            .iter()
            .map(|joint| (joint.parts, joint.joint.motion == JointMotion::RigidLink));
        let bolts = self.bolts.iter().filter_map(|bolt| match bolt {
            BoltSetup::Bar { parts, .. } => Some((*parts, false)),
            BoltSetup::Cut { .. } => None,
        });
        contacts.chain(joints).chain(bolts)
    }

    fn groups(&self, firm_only: bool) -> Vec<Vec<usize>> {
        let mut group: Vec<usize> = (0..self.parts.len()).collect();
        for ([a, b], is_firm) in self.links() {
            if is_firm || !firm_only {
                let (from, to) = (group[a], group[b]);
                for member in &mut group {
                    if *member == from {
                        *member = to;
                    }
                }
            }
        }
        let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (part, group) in group.into_iter().enumerate() {
            members.entry(group).or_default().push(part);
        }
        members.into_values().collect()
    }

    fn hold_loose_parts(&mut self, model: &SolidModel) -> Result<(), CaseError> {
        let nodes_of = |parts: &[usize]| -> BTreeSet<usize> {
            parts
                .iter()
                .flat_map(|&part| &self.parts[part].nodes)
                .copied()
                .collect()
        };
        let held: Vec<Vec<Support>> = model
            .case
            .steps()
            .iter()
            .map(|step| model.held(step))
            .collect();
        let is_held = |parts: &[usize]| {
            held.iter()
                .all(|supports| supports_hold(nodes_of(parts), &model.mesh.points, supports))
        };
        for group in self.groups(false) {
            if !is_held(&group) {
                let names: Vec<_> = group
                    .iter()
                    .map(|&part| self.parts[part].name.as_str())
                    .collect();
                return Err(CaseError::UnderConstrained {
                    detail: format!(
                        "nothing holds {}. No contact, bolt or joint leads from there to a part with enough support in every step. Add the missing contact, or a support",
                        names.join(", ")
                    ),
                });
            }
        }
        let loose: Vec<(usize, [bool; 3])> = self
            .groups(true)
            .into_iter()
            .filter(|group| !is_held(group))
            .flat_map(|group| {
                let ends: Vec<usize> = group
                    .iter()
                    .flat_map(|&part| outermost(&model.mesh.points, &self.parts[part].nodes))
                    .collect();
                let holds = |axes: [bool; 3]| {
                    held.iter().all(|supports| {
                        let mut all = supports.clone();
                        all.push(Support {
                            name: String::new(),
                            nodes: ends.clone(),
                            axes,
                        });
                        supports_hold(nodes_of(&group), &model.mesh.points, &all)
                    })
                };
                let mut axes = [true; 3];
                for axis in 0..3 {
                    let mut fewer = axes;
                    fewer[axis] = false;
                    if holds(fewer) {
                        axes = fewer;
                    }
                }
                group.into_iter().map(move |part| (part, axes))
            })
            .collect();
        let stiffness_of = model.elastic_of_cells();
        let modulus = (0..model.mesh.elements.len())
            .map(|element| stiffness_of(element).0)
            .fold(f64::INFINITY, f64::min);
        self.grounds = loose
            .into_iter()
            .map(|(part, axes)| {
                let nodes = outermost(&model.mesh.points, &self.parts[part].nodes);
                let points: Vec<Vector> = self.parts[part]
                    .nodes
                    .iter()
                    .map(|&node| model.mesh.points[node])
                    .collect();
                Ground {
                    part,
                    stiffness: GROUND_STIFFNESS * modulus * extent(&points) / nodes.len() as f64,
                    nodes,
                    axes,
                }
            })
            .collect();
        Ok(())
    }

    pub(crate) fn seated(&self, model: &SolidModel) -> SolidModel {
        let mut seated = model.clone();
        let mut moved = BTreeSet::new();
        for (&node, &shift) in self.pairs.iter().flat_map(|pair| &pair.seated) {
            if moved.insert(node) {
                seated.mesh.points[node] = add(seated.mesh.points[node], shift);
            }
        }
        seated
    }

    pub(crate) fn shapes(&self, model: &SolidModel) -> Option<Vec<Shape>> {
        let volumes = model.mesh.element_volumes();
        self.parts
            .iter()
            .map(|part| {
                let surface: Vec<Vector> = nodes_of(&model.mesh, &part.skin)
                    .into_iter()
                    .map(|node| model.mesh.points[node])
                    .collect();
                let volume = model
                    .mesh
                    .elements
                    .iter()
                    .zip(&volumes)
                    .filter(|(nodes, _)| part.nodes.contains(&nodes[0]))
                    .map(|(_, volume)| volume)
                    .sum();
                Shape::of_surface(&surface, volume)
            })
            .collect()
    }

    pub(crate) fn contact_name(&self, index: usize) -> Option<String> {
        Some(self.pairs.get(index)?.contact.name.to_string())
    }

    pub(crate) fn has_bolts(&self) -> bool {
        !self.bolts.is_empty()
    }
}

fn is_large(model: &SolidModel) -> bool {
    model.case.steps().iter().any(|step| {
        matches!(
            step.analysis,
            crate::general::Analysis::Static {
                displacement: DisplacementTheory::Large,
                ..
            }
        )
    })
}

fn halves(mesh: &SolidMesh, sides: &Sides) -> Option<[Sides; 2]> {
    let normals: Vec<Vector> = sides
        .iter()
        .map(|&side| side_normal(mesh, &mesh.points, side))
        .collect();
    let mut direction = normals[0];
    for _ in 0..50 {
        let turned = normals.iter().fold([0.; 3], |sum, &normal| {
            add(sum, scale(normal, dot(normal, direction)))
        });
        direction = unit(turned)?;
    }
    let (one, other): (Vec<_>, Vec<_>) = sides
        .iter()
        .zip(&normals)
        .partition(|(_, normal)| dot(**normal, direction) > 0.);
    let only_sides = |half: Vec<(&(usize, usize), &Vector)>| -> Sides {
        half.into_iter().map(|(&side, _)| side).collect()
    };
    (!one.is_empty() && !other.is_empty()).then(|| [only_sides(one), only_sides(other)])
}

fn outermost(points: &[Vector], nodes: &BTreeSet<usize>) -> Vec<usize> {
    let signs = [-1., 1.];
    let mut found = BTreeSet::new();
    for x in signs {
        for y in signs {
            for z in signs {
                let along = |node: &usize| dot(points[*node], [x, y, z]);
                found.extend(
                    nodes
                        .iter()
                        .max_by(|a, b| along(a).total_cmp(&along(b)))
                        .copied(),
                );
            }
        }
    }
    found.into_iter().collect()
}
