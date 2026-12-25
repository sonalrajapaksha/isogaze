use super::{Assembly, BoltSetup, JointSetup, Sides};
use crate::{
    calculix::write_set,
    general::{ContactBehaviour, JointMotion},
    geometry::Vector,
};
use std::fmt::Write;

const BOLT_NODES: &str = "_BOLTS";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoltPhase {
    Tighten,
    Hold,
}

fn surface(deck: &mut String, name: &str, sides: &Sides) {
    writeln!(deck, "*SURFACE,NAME={name},TYPE=ELEMENT").unwrap();
    for (element, side) in sides {
        writeln!(deck, "{},S{}", element + 1, side + 1).unwrap();
    }
}

fn equation(deck: &mut String, terms: &[(usize, usize, f64)]) {
    writeln!(deck, "*EQUATION\n{}", terms.len()).unwrap();
    for line in terms.chunks(4) {
        let line: Vec<_> = line
            .iter()
            .map(|(node, axis, factor)| format!("{},{},{factor:.12e}", node + 1, axis + 1))
            .collect();
        writeln!(deck, "{}", line.join(",")).unwrap();
    }
}

fn same_across(deck: &mut String, axis: Vector, first: usize, second: usize) {
    let main = (0..3)
        .max_by(|&a, &b| axis[a].abs().total_cmp(&axis[b].abs()))
        .expect("three axes");
    for other in (0..3).filter(|&other| other != main) {
        let slope = axis[other] / axis[main];
        let mut terms = vec![(first, other, 1.), (second, other, -1.)];
        if slope.abs() > 1e-12 {
            terms.push((first, main, -slope));
            terms.push((second, main, slope));
        }
        equation(deck, &terms);
    }
}

fn same(deck: &mut String, first: usize, second: usize) {
    for axis in 0..3 {
        equation(deck, &[(first, axis, 1.), (second, axis, -1.)]);
    }
}

impl JointSetup {
    fn write(&self, deck: &mut String, index: usize) {
        let [place, turn, other_place, other_turn] =
            std::array::from_fn(|offset| self.first_control + offset);
        for (side, (place, turn)) in [(place, turn), (other_place, other_turn)]
            .into_iter()
            .enumerate()
        {
            write_set(
                deck,
                &format!("*NSET,NSET=_J{index}_{side}"),
                &self.nodes[side],
            );
            writeln!(
                deck,
                "*RIGID BODY,NSET=_J{index}_{side},REF NODE={},ROT NODE={}",
                place + 1,
                turn + 1
            )
            .unwrap();
        }
        match self.joint.motion {
            JointMotion::RigidLink => {
                same(deck, place, other_place);
                same(deck, turn, other_turn);
            }
            JointMotion::Hinge { axis, .. } => {
                same(deck, place, other_place);
                same_across(deck, axis, turn, other_turn);
            }
            JointMotion::Slider { axis } => {
                same_across(deck, axis, place, other_place);
                same(deck, turn, other_turn);
            }
        }
    }
}

impl Assembly {
    pub(crate) fn model_cards(&self, elements: usize) -> String {
        let mut deck = String::new();
        let mut next_element = elements;
        if !self.controls.is_empty() {
            deck.push_str("*NODE\n");
            for (index, [x, y, z]) in self.controls.iter().enumerate() {
                writeln!(
                    deck,
                    "{},{x:.10e},{y:.10e},{z:.10e}",
                    self.mesh_nodes + index + 1
                )
                .unwrap();
            }
        }
        for (index, pair) in self.pairs.iter().enumerate() {
            surface(&mut deck, &format!("_C{index}S"), &pair.slave);
            surface(&mut deck, &format!("_C{index}M"), &pair.master);
            let sticking = super::STICK_TO_NORMAL * pair.stiffness;
            let (law, friction) = match pair.contact.behaviour {
                ContactBehaviour::Bonded => ("TIED", Some(1.)),
                ContactBehaviour::Frictionless => ("LINEAR", None),
                ContactBehaviour::Friction {
                    friction_coefficient,
                } => ("LINEAR", Some(friction_coefficient)),
            };
            writeln!(
                deck,
                "*SURFACE INTERACTION,NAME=_I{index}\n*SURFACE BEHAVIOR,PRESSURE-OVERCLOSURE={law}\n{:.10e}",
                pair.stiffness
            )
            .unwrap();
            if let Some(friction) = friction {
                writeln!(deck, "*FRICTION\n{friction:.10e},{sticking:.10e}").unwrap();
            }
            writeln!(
                deck,
                "*CONTACT PAIR,INTERACTION=_I{index},TYPE=SURFACE TO SURFACE\n_C{index}S,_C{index}M"
            )
            .unwrap();
            let clearance = if pair.contact.is_bonded() {
                Some(0.)
            } else {
                pair.contact.clearance_m
            };
            if let Some(clearance) = clearance {
                writeln!(
                    deck,
                    "*CLEARANCE,MASTER=_C{index}M,SLAVE=_C{index}S,VALUE={clearance:.10e}"
                )
                .unwrap();
            }
        }
        for (index, bolt) in self.bolts.iter().enumerate() {
            match bolt {
                BoltSetup::Cut {
                    sides,
                    normal: [x, y, z],
                    control,
                    ..
                } => {
                    surface(&mut deck, &format!("_B{index}"), sides);
                    writeln!(
                        deck,
                        "*PRE-TENSION SECTION,SURFACE=_B{index},NODE={}\n{x:.10e},{y:.10e},{z:.10e}",
                        control + 1
                    )
                    .unwrap();
                }
                BoltSetup::Bar {
                    seats: [head, nut],
                    axis,
                    stiffness,
                    stretch,
                    control,
                    ..
                } => {
                    let mut terms = vec![(*stretch, 0, -1.)];
                    for (seat, sign) in [(nut, 1.), (head, -1.)] {
                        for (&node, &share) in seat {
                            for (component, &direction) in axis.iter().enumerate() {
                                let factor = sign * share * direction;
                                if factor.abs() > 1e-14 {
                                    terms.push((node, component, factor));
                                }
                            }
                        }
                    }
                    equation(&mut deck, &terms);
                    next_element += 1;
                    writeln!(
                        deck,
                        "*ELEMENT,TYPE=SPRING2,ELSET=_B{index}\n{next_element},{},{}\n*SPRING,ELSET=_B{index}\n1,1\n{stiffness:.10e},0.,",
                        stretch + 1,
                        control + 1
                    )
                    .unwrap();
                }
            }
        }
        if !self.bolts.is_empty() {
            let controls: Vec<_> = self.bolts.iter().map(BoltSetup::control).collect();
            write_set(&mut deck, &format!("*NSET,NSET={BOLT_NODES}"), &controls);
        }
        for (index, joint) in self.joints.iter().enumerate() {
            joint.write(&mut deck, index);
        }
        for (index, ground) in self.grounds.iter().enumerate() {
            for axis in (1..=3).filter(|axis| ground.axes[axis - 1]) {
                writeln!(deck, "*ELEMENT,TYPE=SPRING1,ELSET=_G{index}_{axis}").unwrap();
                for node in &ground.nodes {
                    next_element += 1;
                    writeln!(deck, "{next_element},{}", node + 1).unwrap();
                }
                writeln!(
                    deck,
                    "*SPRING,ELSET=_G{index}_{axis}\n{axis}\n{:.10e},0.,",
                    ground.stiffness
                )
                .unwrap();
            }
        }
        deck
    }

    pub(crate) fn step_cards(&self, phase: BoltPhase) -> String {
        let mut deck = String::new();
        let bars: Vec<_> = self
            .bolts
            .iter()
            .filter_map(|bolt| match bolt {
                BoltSetup::Bar {
                    stretch, control, ..
                } => Some([*stretch, *control]),
                BoltSetup::Cut { .. } => None,
            })
            .flatten()
            .collect();
        if !bars.is_empty() {
            deck.push_str("*BOUNDARY\n");
            for node in bars {
                writeln!(deck, "{},2,3", node + 1).unwrap();
            }
        }
        for bolt in &self.bolts {
            let control = bolt.control() + 1;
            match (phase, bolt) {
                (BoltPhase::Hold, _) => {
                    writeln!(deck, "*BOUNDARY,FIXED\n{control},1,1").unwrap();
                }
                (BoltPhase::Tighten, bolt) => {
                    let sign = if matches!(bolt, BoltSetup::Cut { .. }) {
                        1.
                    } else {
                        -1.
                    };
                    writeln!(
                        deck,
                        "*CLOAD\n{control},1,{:.10e}",
                        sign * bolt.bolt().preload_n
                    )
                    .unwrap();
                }
            }
        }
        deck
    }

    pub(crate) fn requests(&self) -> String {
        let mut deck = String::new();
        if !self.bolts.is_empty() {
            writeln!(deck, "*NODE PRINT,NSET={BOLT_NODES},FREQUENCY=100000\nRF").unwrap();
        }
        if !self.pairs.is_empty() {
            deck.push_str("*CONTACT FILE,FREQUENCY=100000\nCDIS,CSTR\n");
        }
        for index in 0..self.pairs.len() {
            writeln!(
                deck,
                "*CONTACT PRINT,SLAVE=_C{index}S,MASTER=_C{index}M,FREQUENCY=100000\nCF"
            )
            .unwrap();
        }
        deck
    }
}
