use super::{Assembly, BoltSetup, Opposite, Pair, deepest_overlap, node_normals, nodes_of};
use crate::{
    CaseError, SolveError, calculix,
    faces::integrate,
    general::{BoltModel, ContactBehaviour, Place, Quantity, Sliding},
    geometry::*,
    solid_analysis::{SolidModel, outputs::vector_component},
    solid_mesh::side_nodes,
};
use isogaze_verify::analysis::contact::{
    AssemblyEvidence, BoltResult, ContactResult, PartBalance, PartOverlap,
};
use std::collections::{BTreeMap, BTreeSet};

const CONTACT_VALUES: usize = 6;
const PRESSURE: usize = 3;
const SAME_TIME: f64 = 1e-6;
const SMALLEST_AXIS_SHARE: f64 = 0.01;
const FLAT: f64 = 0.99;
const SMALLEST_NET_SHARE: f64 = 0.2;

#[derive(Debug, Default)]
pub(crate) struct Printed {
    contacts: Vec<(usize, f64, Vector)>,
    bolts: Vec<(usize, f64, f64)>,
}

fn malformed() -> SolveError {
    SolveError::Failed("malformed CalculiX table of contact or bolt forces".into())
}

fn row(line: &str) -> Option<Vec<f64>> {
    line.split_whitespace()
        .map(|word| word.parse().ok())
        .collect()
}

impl Printed {
    pub(crate) fn parse(text: &str) -> Result<Self, SolveError> {
        let mut found = Self::default();
        let mut lines = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .peekable();
        while let Some(line) = lines.next() {
            let time = || {
                line.split_whitespace()
                    .last()
                    .and_then(|word| word.parse::<f64>().ok())
                    .ok_or_else(malformed)
            };
            let title = line.trim_start();
            if let Some(rest) = title.strip_prefix("statistics for slave set _C") {
                let index = rest
                    .split_once('S')
                    .and_then(|(index, _)| index.parse().ok())
                    .ok_or_else(malformed)?;
                lines.next();
                let force = lines.next().and_then(row).ok_or_else(malformed)?;
                let [x, y, z, ..] = force[..] else {
                    return Err(malformed());
                };
                found.contacts.push((index, time()?, [x, y, z]));
            } else if title.starts_with("forces (fx,fy,fz) for set _BOLTS") {
                let time = time()?;
                while let Some(values) = lines.peek().and_then(|line| row(line)) {
                    let [node, force, ..] = values[..] else {
                        return Err(malformed());
                    };
                    found.bolts.push((node as usize - 1, time, force));
                    lines.next();
                }
            }
        }
        Ok(found)
    }

    fn contact(&self, index: usize, end: f64) -> Vector {
        self.contacts
            .iter()
            .rev()
            .find(|(known, time, _)| *known == index && (time - end).abs() < SAME_TIME * end)
            .map_or([0.; 3], |(_, _, force)| *force)
    }

    fn bolt(&self, control: usize, end: f64) -> f64 {
        self.bolts
            .iter()
            .rev()
            .find(|(known, time, _)| *known == control && (time - end).abs() < SAME_TIME * end)
            .map_or(f64::NAN, |(_, _, force)| *force)
    }
}

pub(crate) struct StepForces<'a> {
    pub(crate) block: &'a str,
    pub(crate) end: f64,
    pub(crate) shape: &'a [Vector],
    pub(crate) displacement: &'a [Vector],
    pub(crate) stress: &'a [[f64; 6]],
    pub(crate) applied: &'a BTreeMap<usize, Vector>,
    pub(crate) reaction: &'a BTreeMap<usize, Vector>,
    pub(crate) volume_above_strength: Option<f64>,
}

#[derive(Debug)]
pub(crate) struct AssemblyState {
    pub(crate) evidence: AssemblyEvidence,
    pub(crate) pressure_pa: Vec<f64>,
}

impl AssemblyState {
    pub(crate) fn largest_force_n(&self) -> f64 {
        let contacts = self
            .evidence
            .contacts
            .iter()
            .map(|contact| norm(contact.force_on_first_n).max(contact.pressing_force_n));
        let bolts = self
            .evidence
            .bolts
            .iter()
            .map(|bolt| bolt.preload_n.max(bolt.force_n));
        contacts.chain(bolts).fold(0., f64::max)
    }
}

impl Assembly {
    pub(crate) fn bolt_pull(&self, printed: &Printed, end: f64) -> BTreeMap<usize, Vector> {
        let mut pull = BTreeMap::new();
        for setup in &self.bolts {
            let BoltSetup::Bar {
                seats,
                axis,
                control,
                ..
            } = setup
            else {
                continue;
            };
            let force = -printed.bolt(*control, end);
            for (seat, sign) in seats.iter().zip([1., -1.]) {
                for (&node, share) in seat {
                    let known = pull.entry(node).or_insert([0.; 3]);
                    *known = add(*known, scale(*axis, sign * share * force));
                }
            }
        }
        pull
    }

    pub(crate) fn read(
        &self,
        model: &SolidModel,
        printed: &Printed,
        step: &StepForces,
    ) -> Result<AssemblyState, SolveError> {
        let points = model.mesh.points.len();
        let values = if self.pairs.is_empty() {
            vec![0.; CONTACT_VALUES * points]
        } else {
            calculix::read_field(step.block, "CONTACT", CONTACT_VALUES, points)?
        };
        let at = |node: usize, component: usize| values[CONTACT_VALUES * node + component];
        let mut on_parts = vec![[0.; 3]; self.parts.len()];
        let mut sizes = on_parts.clone();
        let mut push = |part: usize, force: Vector| {
            on_parts[part] = add(on_parts[part], force);
            sizes[part] = add(sizes[part], force.map(f64::abs));
        };
        for (part, known) in self.parts.iter().enumerate() {
            for forces in [step.applied, step.reaction] {
                for (_, &force) in forces.iter().filter(|(node, _)| known.nodes.contains(node)) {
                    push(part, force);
                }
            }
        }
        let contacts = self
            .pairs
            .iter()
            .enumerate()
            .map(|(index, pair)| {
                let force = printed.contact(index, step.end);
                push(pair.parts[0], force);
                push(pair.parts[1], scale(force, -1.));
                self.contact_result(model, pair, force, step.shape, step.stress, &at)
            })
            .collect();
        let bolts = self
            .bolts
            .iter()
            .map(|setup| {
                let bolt = setup.bolt();
                let sign = match setup {
                    BoltSetup::Cut { .. } => 1.,
                    BoltSetup::Bar { .. } => -1.,
                };
                let force_n = sign * printed.bolt(setup.control(), step.end);
                if let BoltSetup::Bar { parts, axis, .. } = setup {
                    push(parts[0], scale(*axis, force_n));
                    push(parts[1], scale(*axis, -force_n));
                }
                let material = match &bolt.model {
                    BoltModel::Simple { material, .. } => material,
                    BoltModel::Detailed => {
                        &model
                            .case
                            .bodies()
                            .iter()
                            .find(|body| body.name == bolt.bodies[0])
                            .expect("a parsed bolt names known bodies")
                            .material
                    }
                };
                BoltResult {
                    name: bolt.name.to_string(),
                    preload_n: bolt.preload_n,
                    force_after_tightening_n: sign * printed.bolt(setup.control(), 1.),
                    force_n,
                    section_area_m2: setup.area_m2(),
                    strength_pa: model
                        .case
                        .materials()
                        .iter()
                        .find(|known| known.name == *material)
                        .and_then(|known| known.origin.as_ref()?.strength_pa),
                }
            })
            .collect();
        let mut stabilisation = vec![[0.; 3]; self.parts.len()];
        let mut in_springs = stabilisation.clone();
        for ground in &self.grounds {
            for &node in &ground.nodes {
                let force = std::array::from_fn(|axis| {
                    if ground.axes[axis] {
                        -ground.stiffness * step.displacement[node][axis]
                    } else {
                        0.
                    }
                });
                stabilisation[ground.part] = add(stabilisation[ground.part], force);
                in_springs[ground.part] = add(in_springs[ground.part], force.map(f64::abs));
            }
        }
        let has_joint = |part: usize| self.joints.iter().any(|joint| joint.parts.contains(&part));
        let parts = self
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| PartBalance {
                name: part.name.clone(),
                net_force_n: (!has_joint(index))
                    .then(|| norm(add(on_parts[index], stabilisation[index]))),
                stabilisation_n: norm(in_springs[index]),
                stabilisation_relative: spring_share(in_springs[index], sizes[index]),
            })
            .collect();
        Ok(AssemblyState {
            evidence: AssemblyEvidence {
                contacts,
                bolts,
                parts,
                undeclared_overlaps: self.undeclared_overlaps(model, step.shape),
                volume_above_strength: step.volume_above_strength,
            },
            pressure_pa: (0..points).map(|node| at(node, PRESSURE)).collect(),
        })
    }

    fn own_nodes(&self, model: &SolidModel, pair: &Pair) -> BTreeSet<usize> {
        let all = nodes_of(&model.mesh, &pair.slave);
        let others: BTreeSet<usize> = self
            .pairs
            .iter()
            .filter(|other| !std::ptr::eq(*other, pair))
            .flat_map(|other| nodes_of(&model.mesh, &other.slave))
            .collect();
        let own: BTreeSet<usize> = all.difference(&others).copied().collect();
        if own.is_empty() { all } else { own }
    }

    fn contact_result(
        &self,
        model: &SolidModel,
        pair: &Pair,
        force: Vector,
        shape: &[Vector],
        stress: &[[f64; 6]],
        at: &impl Fn(usize, usize) -> f64,
    ) -> ContactResult {
        let nodes = self.own_nodes(model, pair);
        let largest =
            |value: &dyn Fn(usize) -> f64| nodes.iter().map(|&node| value(node)).fold(0., f64::max);
        let largest_pressure_pa = largest(&|node| at(node, PRESSURE));
        let is_given = pair.contact.clearance_m.is_some();
        let measure = super::measure_of(&model.mesh, &pair.slave);
        let pushes: Vec<Vector> = node_normals(&model.mesh, shape, &pair.slave)
            .into_iter()
            .filter_map(|(node, normal)| {
                let share = measure.node_share.get(&node)? * measure.area;
                Some(scale(normal, share * at(node, PRESSURE)))
            })
            .collect();
        let pressing_force_n = measure
            .node_share
            .iter()
            .map(|(&node, share)| measure.area * share * at(node, PRESSURE))
            .sum::<f64>()
            .max(0.);
        let error = pressure_error(&pair.contact.behaviour, &pushes, force);
        ContactResult {
            name: pair.contact.name.to_string(),
            bonded: pair.contact.is_bonded(),
            small_sliding: pair.contact.sliding == Sliding::Small,
            may_stay_open: pair.contact.may_stay_open,
            force_on_first_n: scale(force, if pair.slave_is_first { 1. } else { -1. }),
            pressing_force_n,
            pressure_error_relative: error,
            pressure_against_stress_relative: (error.is_none()
                && !pair.contact.is_bonded()
                && pressing_force_n > 0.)
                .then(|| {
                    let faces = pair
                        .slave
                        .iter()
                        .map(|&(element, side)| side_nodes(&model.mesh.elements, element, side));
                    let below = push_of_stress(shape, faces, stress);
                    (pressing_force_n - below).abs() / pressing_force_n.max(below)
                }),
            largest_pressure_pa,
            largest_slip_m: largest(&|node| {
                if at(node, PRESSURE) > 0. {
                    at(node, 1).hypot(at(node, 2))
                } else {
                    0.
                }
            }),
            penetration_m: if is_given || pair.contact.is_bonded() {
                largest_pressure_pa / pair.stiffness
            } else {
                deepest_overlap(&model.mesh, shape, &pair.slave, &pair.master)
            },
            initial_overlap_m: pair.initial_overlap_m,
            clearance_given: is_given,
            element_edge_m: pair.edge_m,
        }
    }

    fn undeclared_overlaps(&self, model: &SolidModel, shape: &[Vector]) -> Vec<PartOverlap> {
        let boxes: Vec<(Vector, Vector)> = self
            .parts
            .iter()
            .map(|part| {
                let points: Vec<Vector> = part.nodes.iter().map(|&node| shape[node]).collect();
                bounds(&points).expect("a part has nodes")
            })
            .collect();
        let mut found = Vec::new();
        for first in 0..self.parts.len() {
            for second in first + 1..self.parts.len() {
                let is_declared = self
                    .links()
                    .any(|(parts, _)| parts == [first, second] || parts == [second, first]);
                let (one, other) = (boxes[first], boxes[second]);
                let is_apart =
                    (0..3).any(|axis| one.0[axis] >= other.1[axis] || other.0[axis] >= one.1[axis]);
                if is_declared || is_apart {
                    continue;
                }
                let [first, second] = [first, second].map(|part| &self.parts[part]);
                let depth_m = deepest_inside(model, shape, first, second, other)
                    .max(deepest_inside(model, shape, second, first, one));
                if depth_m > 0. {
                    let measure = super::measure_of(&model.mesh, &first.skin);
                    found.push(PartOverlap {
                        first: first.name.clone(),
                        second: second.name.clone(),
                        depth_m,
                        element_edge_m: (measure.area / first.skin.len() as f64).sqrt(),
                    });
                }
            }
        }
        found
    }

    pub(crate) fn require_outputs(&self, model: &SolidModel) -> Result<(), CaseError> {
        for output in model.case.outputs() {
            let Quantity::ContactPressure { place } = &output.quantity else {
                continue;
            };
            let on_slave = |node: &usize| {
                self.pairs
                    .iter()
                    .any(|pair| nodes_of(&model.mesh, &pair.slave).contains(node))
            };
            if model.weights(place)?.keys().all(on_slave) {
                continue;
            }
            let regions: Vec<_> = self
                .pairs
                .iter()
                .map(|pair| {
                    let finer = usize::from(!pair.slave_is_first);
                    pair.contact.surfaces[finer].to_string()
                })
                .collect();
            let place = match place {
                Place::Region { region, .. } => region.to_string(),
                Place::Point { point_m } => format!("{point_m:?} m"),
            };
            return Err(CaseError::UnsuitableRegion {
                region: place,
                detail: format!(
                    "output {} asks for a contact pressure there. The solver gives it on the surface with the finer mesh of each contact: {}",
                    output.name,
                    regions.join(", ")
                ),
            });
        }
        Ok(())
    }
}

fn spring_share(springs: Vector, forces: Vector) -> f64 {
    let least = SMALLEST_AXIS_SHARE * forces.into_iter().fold(0., f64::max);
    (0..3)
        .filter(|&axis| springs[axis] > 0.)
        .map(|axis| springs[axis] / forces[axis].max(least))
        .fold(0., f64::max)
}

fn deepest_inside(
    model: &SolidModel,
    shape: &[Vector],
    part: &super::Part,
    other: &super::Part,
    (low, high): (Vector, Vector),
) -> f64 {
    let skin = Opposite::new(&model.mesh, shape, &other.skin);
    nodes_of(&model.mesh, &part.skin)
        .into_iter()
        .map(|node| shape[node])
        .filter(|point| (0..3).all(|axis| (low[axis]..high[axis]).contains(&point[axis])))
        .filter_map(|point| skin.gap(point, None))
        .fold(0., |deepest, gap| f64::max(deepest, -gap))
}

pub(crate) fn output(state: &AssemblyState, quantity: &Quantity) -> Option<f64> {
    match quantity {
        Quantity::ContactForce { contact, component } => state
            .evidence
            .contacts
            .iter()
            .find(|known| known.name == contact.as_str())
            .map(|known| vector_component(*component, known.force_on_first_n)),
        Quantity::BoltForce { bolt } => state
            .evidence
            .bolts
            .iter()
            .find(|known| known.name == bolt.as_str())
            .map(|known| known.force_n),
        _ => None,
    }
}

fn push_of_stress(
    shape: &[Vector],
    faces: impl Iterator<Item = Vec<usize>>,
    stress: &[[f64; 6]],
) -> f64 {
    let mut push = 0.;
    for face in faces {
        integrate(shape, &face, |point| {
            let [xx, yy, zz, xy, yz, zx] = std::array::from_fn(|part| {
                face.iter()
                    .zip(point.shape)
                    .map(|(&node, share)| share * stress[node][part])
                    .sum::<f64>()
            });
            let area = point.area;
            let pull = [
                dot([xx, xy, zx], area),
                dot([xy, yy, yz], area),
                dot([zx, yz, zz], area),
            ];
            push -= dot(pull, area) / norm(area);
        });
    }
    push
}

fn pressure_error(
    behaviour: &ContactBehaviour,
    pushes: &[Vector],
    force_on_slave: Vector,
) -> Option<f64> {
    let without_signs: f64 = pushes.iter().map(|&push| norm(push)).sum();
    let push = pushes.iter().fold([0.; 3], |sum, &push| add(sum, push));
    let share = norm(push) / without_signs;
    let smallest = match behaviour {
        ContactBehaviour::Bonded => return None,
        ContactBehaviour::Frictionless => SMALLEST_NET_SHARE,
        ContactBehaviour::Friction { .. } => FLAT,
    };
    if share.is_nan() || share < smallest {
        return None;
    }
    let along = -dot(force_on_slave, unit(push)?);
    Some((norm(push) - along).abs() / norm(push).max(along))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_sideways_force_is_not_hidden_by_a_large_clamping_force() {
        assert!(spring_share([1., 0., 1e-3], [1., 0., 900.]) > 0.1);
        assert!(spring_share([1e-6, 1e-6, 1e-3], [0., 0., 900.]) < 1e-5);
        assert_eq!(spring_share([0.; 3], [0.; 3]), 0.);
    }

    #[test]
    fn forces_are_read_for_each_contact_bolt_and_time() {
        let text = "\n statistics for slave set _C1S, master set _C1M and time  0.1000000E+01\n\n   total surface force (fx,fy,fz) and moment about the origin (mx,my,mz)\n\n    3.0E-13 -2.0E-12 -9.0E+04 -1.3E+03  1.3E+03 -3.0E-14\n\n forces (fx,fy,fz) for set _BOLTS and time  0.2000000E+01\n\n       142  1.994319E+04  0.000000E+00  0.000000E+00\n       144 -5.000000E+03  0.000000E+00  0.000000E+00\n";
        let printed = Printed::parse(text).unwrap();
        assert_eq!(printed.contact(1, 1.), [3e-13, -2e-12, -9e4]);
        assert_eq!(printed.contact(1, 2.), [0.; 3]);
        assert_eq!(printed.bolt(141, 2.), 19943.19);
        assert_eq!(printed.bolt(143, 2.), -5e3);
        assert!(printed.bolt(141, 1.).is_nan());
    }

    #[test]
    fn the_stress_below_a_surface_gives_its_push() {
        let square = [[0., 0., 0.], [2., 0., 0.], [2., 3., 0.], [0., 3., 0.]];
        let stress = [[7., 5., -4., 1., 2., 3.]; 4];
        let push = push_of_stress(&square, [vec![0, 1, 2, 3]].into_iter(), &stress);
        assert!((push - 24.).abs() < 1e-12);
    }

    #[test]
    fn a_rough_pressure_does_not_add_up_to_the_force() {
        let quarter_ring: Vec<Vector> = (0..9)
            .map(|step| (f64::from(step) * 10. + 5.).to_radians())
            .map(|angle| [angle.cos(), angle.sin(), 0.])
            .collect();
        let sum = quarter_ring
            .iter()
            .fold([0.; 3], |sum, &push| add(sum, push));
        let smooth = ContactBehaviour::Frictionless;
        let error =
            |factor: f64| pressure_error(&smooth, &quarter_ring, scale(sum, -factor)).unwrap();
        assert!(error(1.) < 1e-12);
        assert!((error(0.5) - 0.5).abs() < 1e-12);
        let rough = ContactBehaviour::Friction {
            friction_coefficient: 0.2,
        };
        assert_eq!(pressure_error(&rough, &quarter_ring, sum), None);
        assert_eq!(
            pressure_error(&smooth, &[[1., 0., 0.], [-1., 0., 0.]], [0.; 3]),
            None
        );
        assert_eq!(pressure_error(&smooth, &[[0.; 3]], [0.; 3]), None);
    }
}
