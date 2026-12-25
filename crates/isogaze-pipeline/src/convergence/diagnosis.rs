use crate::{RefinedPlace, calculix, geometry::*, solid::extent};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const LAST_TRIES: usize = 12;
const SWINGING_TRIES: f64 = 24.;
const FOLDING: f64 = 0.1;
const FAR_AWAY: f64 = 10.;
const NODES_ON_ELEMENT_LINES: usize = 20;
const HEXAHEDRON_SIDES: [[usize; 4]; 6] = [
    [0, 1, 2, 3],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [1, 2, 6, 5],
    [2, 3, 7, 6],
    [3, 0, 4, 7],
];
const TETRAHEDRON_SIDES: [[usize; 3]; 4] = [[0, 1, 2], [0, 3, 1], [1, 3, 2], [2, 3, 0]];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopCause {
    NoEquilibrium,
    TooManyIncrements,
    RunsAway,
    OutOfTime,
    SwingsUntilOutOfTime,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RemainingForce {
    pub force_n: f64,
    pub axis: char,
    pub at_m: [f64; 3],
    pub node: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_size_m: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChangingContact {
    pub contact: String,
    pub fewest_points: usize,
    pub most_points: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FoldingElement {
    pub element: usize,
    pub at_m: [f64; 3],
    pub size_m: f64,
    pub shape_before: f64,
    pub shape_now: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Diagnosis {
    pub cause: StopCause,
    pub solver_step: usize,
    pub load_reached: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_force: Option<RemainingForce>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changing_contact: Option<ChangingContact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folding_element: Option<FoldingElement>,
}

pub(crate) struct StoppedFiles<'a> {
    pub(crate) deck: &'a str,
    pub(crate) log: &'a str,
    pub(crate) status: &'a str,
    pub(crate) fields: &'a str,
    pub(crate) is_out_of_time: bool,
}

#[derive(Default)]
struct DeckModel {
    points: HashMap<usize, Vector>,
    elements: BTreeMap<usize, Vec<usize>>,
    surfaces: HashMap<String, Vec<(usize, usize)>>,
    contacts: Vec<(String, String)>,
}

fn parameter<'a>(card: &'a str, wanted: &str) -> Option<&'a str> {
    card.split(',').skip(1).find_map(|word| {
        let (name, value) = word.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case(wanted)
            .then_some(value.trim())
    })
}

fn is_card(line: &str, name: &str) -> bool {
    line.split(',')
        .next()
        .is_some_and(|word| word.trim().eq_ignore_ascii_case(name))
}

impl DeckModel {
    fn read(deck: &str) -> Self {
        let mut model = Self::default();
        let mut card = "";
        let mut pending: Vec<usize> = Vec::new();
        for line in deck.lines().filter(|line| !line.starts_with("**")) {
            if line.starts_with('*') {
                if is_card(line, "*STEP") {
                    break;
                }
                card = line;
                pending.clear();
                continue;
            }
            let words: Vec<&str> = line
                .split(',')
                .map(str::trim)
                .filter(|word| !word.is_empty())
                .collect();
            if is_card(card, "*NODE") {
                let numbers: Vec<f64> = words.iter().map_while(|word| word.parse().ok()).collect();
                if let [node, x, y, z] = numbers[..] {
                    model.points.insert(node as usize, [x, y, z]);
                }
            } else if is_card(card, "*ELEMENT") {
                let size = match parameter(card, "TYPE") {
                    Some(kind) if kind.starts_with("C3D20") => NODES_ON_ELEMENT_LINES,
                    Some(kind) if kind.starts_with("C3D10") => 10,
                    Some(kind) if kind.starts_with("C3D8") => 8,
                    Some(kind) if kind.starts_with("C3D4") => 4,
                    _ => continue,
                };
                pending.extend(words.iter().filter_map(|word| word.parse::<usize>().ok()));
                if pending.len() > size {
                    let nodes = pending.split_off(1);
                    model.elements.insert(pending[0], nodes);
                    pending.clear();
                }
            } else if is_card(card, "*SURFACE") {
                if let (Some(name), [element, side]) = (parameter(card, "NAME"), &words[..])
                    && let (Ok(element), Some(Ok(side))) = (
                        element.parse(),
                        side.strip_prefix('S').map(str::parse::<usize>),
                    )
                {
                    model
                        .surfaces
                        .entry(name.to_ascii_uppercase())
                        .or_default()
                        .push((element, side));
                }
            } else if is_card(card, "*CONTACT PAIR")
                && let [slave, master, ..] = words[..]
            {
                model
                    .contacts
                    .push((slave.to_ascii_uppercase(), master.to_ascii_uppercase()));
            }
        }
        model
    }

    fn surface_nodes(&self, name: &str) -> BTreeSet<usize> {
        let sides = self.surfaces.get(name).into_iter().flatten();
        sides
            .filter_map(|&(element, side)| {
                let nodes = self.elements.get(&element)?;
                let corners: &[usize] = match nodes.len() {
                    8 | 20 => HEXAHEDRON_SIDES.get(side.checked_sub(1)?)?,
                    _ => TETRAHEDRON_SIDES.get(side.checked_sub(1)?)?,
                };
                Some(
                    corners
                        .iter()
                        .map(|&corner| nodes[corner])
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect()
    }

    fn element_size(&self, nodes: &[usize]) -> f64 {
        let corners: Vec<Vector> = nodes
            .iter()
            .take(if nodes.len() == 10 { 4 } else { 8 })
            .filter_map(|node| self.points.get(node).copied())
            .collect();
        extent(&corners)
    }

    fn element_size_at(&self, node: usize) -> Option<f64> {
        self.elements
            .values()
            .filter(|nodes| nodes.contains(&node))
            .map(|nodes| self.element_size(nodes))
            .reduce(f64::min)
    }

    fn size(&self) -> f64 {
        let points: Vec<Vector> = self.points.values().copied().collect();
        extent(&points)
    }

    fn contact_near(&self, places: &[Vector]) -> Option<usize> {
        let surfaces: Vec<Vec<Vector>> = self
            .contacts
            .iter()
            .map(|(slave, master)| {
                let mut nodes = self.surface_nodes(slave);
                nodes.extend(self.surface_nodes(master));
                nodes
                    .iter()
                    .filter_map(|node| self.points.get(node).copied())
                    .collect()
            })
            .collect();
        let mut votes = vec![0; surfaces.len()];
        for &place in places {
            let distance = |points: &[Vector]| {
                points
                    .iter()
                    .map(|&point| norm(subtract(point, place)))
                    .fold(f64::INFINITY, f64::min)
            };
            let nearest = surfaces
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)));
            if let Some((index, _)) = nearest {
                votes[index] += 1;
            }
        }
        let best = votes
            .iter()
            .enumerate()
            .rev()
            .max_by_key(|(_, count)| **count);
        best.map(|(index, _)| index)
    }

    fn folding_element(&self, fields: &str) -> Option<FoldingElement> {
        let moved = last_displacement(fields);
        if moved.is_empty() {
            return None;
        }
        let shape = |nodes: &[usize], points: &dyn Fn(usize) -> Option<Vector>| {
            let points: Vec<Vector> = nodes
                .iter()
                .map(|&node| points(node))
                .collect::<Option<_>>()?;
            let cell: Vec<usize> = (0..points.len()).collect();
            Some(calculix::cell_quality(&points, &cell)?.minimum_scaled_jacobian)
        };
        let before = |node: usize| self.points.get(&node).copied();
        let now = |node: usize| Some(add(before(node)?, *moved.get(&node)?));
        self.elements
            .iter()
            .filter_map(|(&element, nodes)| {
                Some((element, nodes, shape(nodes, &before)?, shape(nodes, &now)?))
            })
            .filter(|(_, _, before, now)| *now < FOLDING * before)
            .min_by(|a, b| (a.3 / a.2).total_cmp(&(b.3 / b.2)))
            .and_then(|(element, nodes, shape_before, shape_now)| {
                let corners: Vec<Vector> = nodes
                    .iter()
                    .take(8)
                    .filter_map(|&node| before(node))
                    .collect();
                Some(FoldingElement {
                    element,
                    at_m: centroid(corners.iter().copied())?,
                    size_m: self.element_size(nodes),
                    shape_before,
                    shape_now,
                })
            })
    }
}

fn last_displacement(fields: &str) -> HashMap<usize, Vector> {
    let mut found = HashMap::new();
    let mut is_active = false;
    for line in fields.lines() {
        if let Some(header) = line.strip_prefix(" -4") {
            is_active = header.split_whitespace().next() == Some("DISP");
            if is_active {
                found.clear();
            }
        } else if is_active && line.starts_with(" -1") {
            let number = |start: usize| line.get(start..start + 12)?.trim().parse().ok();
            let node = line.get(3..13).and_then(|text| text.trim().parse().ok());
            if let (Some(node), Some(x), Some(y), Some(z)) =
                (node, number(13), number(25), number(37))
            {
                found.insert(node, [x, y, z]);
            }
        }
    }
    found
}

struct Try {
    force_n: f64,
    node: usize,
    axis: usize,
}

fn tries(log: &str) -> Vec<Try> {
    log.lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("largest residual force=")?;
            let words: Vec<&str> = rest.split_whitespace().collect();
            match words[..] {
                [force, "in", "node", node, "and", "dof", axis] => Some(Try {
                    force_n: force.parse().ok()?,
                    node: node.parse().ok()?,
                    axis: axis.parse().ok()?,
                }),
                _ => None,
            }
        })
        .collect()
}

fn numbers_after(log: &str, start: &str) -> Vec<f64> {
    log.lines()
        .filter_map(|line| line.trim().strip_prefix(start)?.trim().parse().ok())
        .collect()
}

fn reached(status: &str) -> (usize, f64) {
    status
        .lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let [step, _, _, _, _, time, _] = words[..] else {
                return None;
            };
            Some((step.parse().ok()?, time.parse().ok()?))
        })
        .next_back()
        .unwrap_or((1, 0.))
}

pub(crate) fn diagnose(
    files: &StoppedFiles,
    contact_name: impl Fn(usize) -> Option<String>,
) -> Option<Diagnosis> {
    let is_out_of_increments = files.log.contains("max. # of increments reached");
    let is_stuck = files.log.contains("increment size smaller than minimum")
        || files.log.contains("solution seems to diverge");
    let tries = tries(files.log);
    let has_tried = files.is_out_of_time && !tries.is_empty();
    if !is_out_of_increments && !is_stuck && !has_tried {
        return None;
    }
    let model = DeckModel::read(files.deck);
    let tries_in_increment = numbers_after(files.log, "iteration").pop();
    let last = &tries[tries.len().saturating_sub(LAST_TRIES)..];
    let movement = numbers_after(files.log, "largest increment of disp=");
    let runs_away = movement
        .iter()
        .rev()
        .take(LAST_TRIES)
        .any(|&value| value > FAR_AWAY * model.size());
    let (solver_step, load_reached) = reached(files.status);
    let remaining_force = last.last().and_then(|found| {
        Some(RemainingForce {
            force_n: found.force_n,
            axis: *['x', 'y', 'z'].get(found.axis.checked_sub(1)?)?,
            at_m: *model.points.get(&found.node)?,
            node: found.node,
            element_size_m: model.element_size_at(found.node),
        })
    });
    let counts = numbers_after(files.log, "Number of contact spring elements=");
    let counts = &counts[counts.len().saturating_sub(LAST_TRIES)..];
    let extreme = |pick: fn(f64, f64) -> f64| counts.iter().copied().reduce(pick);
    let changing_contact = match (extreme(f64::min), extreme(f64::max)) {
        (Some(fewest), Some(most)) if fewest < most => {
            let places: Vec<Vector> = last
                .iter()
                .filter_map(|found| model.points.get(&found.node).copied())
                .collect();
            model.contact_near(&places).map(|index| ChangingContact {
                contact: contact_name(index).unwrap_or_else(|| format!("{}", index + 1)),
                fewest_points: fewest as usize,
                most_points: most as usize,
            })
        }
        _ => None,
    };
    Some(Diagnosis {
        cause: if runs_away {
            StopCause::RunsAway
        } else if has_tried {
            if tries_in_increment.is_some_and(|count| count >= SWINGING_TRIES) {
                StopCause::SwingsUntilOutOfTime
            } else {
                StopCause::OutOfTime
            }
        } else if is_out_of_increments {
            StopCause::TooManyIncrements
        } else {
            StopCause::NoEquilibrium
        },
        solver_step,
        load_reached,
        remaining_force,
        changing_contact,
        folding_element: model.folding_element(files.fields),
    })
}

impl Diagnosis {
    pub(crate) fn finer_place(&self) -> Option<RefinedPlace> {
        if matches!(
            self.cause,
            StopCause::RunsAway | StopCause::OutOfTime | StopCause::SwingsUntilOutOfTime
        ) {
            return None;
        }
        let (at_m, size) = match (&self.folding_element, &self.remaining_force) {
            (Some(element), _) => (element.at_m, element.size_m),
            (None, Some(force)) => (force.at_m, force.element_size_m?),
            (None, None) => return None,
        };
        Some(RefinedPlace {
            at_m,
            reach_m: 2. * size,
            size_m: size / 2.,
        })
    }
}

fn place([x, y, z]: Vector) -> String {
    format!("({x:.4}, {y:.4}, {z:.4}) m")
}

impl std::fmt::Display for Diagnosis {
    fn fmt(&self, text: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let share = 100. * self.load_reached;
        match self.cause {
            StopCause::NoEquilibrium => write!(
                text,
                "The solver found no equilibrium beyond {share:.0}% of solver step {}.",
                self.solver_step
            ),
            StopCause::TooManyIncrements => write!(
                text,
                "The solver used all its increments and reached {share:.0}% of solver step {}.",
                self.solver_step
            ),
            StopCause::RunsAway => write!(
                text,
                "A part moves away without limit after {share:.0}% of solver step {}. Nothing holds it against the load.",
                self.solver_step
            ),
            StopCause::OutOfTime => write!(
                text,
                "The solver reached its time limit at {share:.0}% of solver step {}, while it still made progress.",
                self.solver_step
            ),
            StopCause::SwingsUntilOutOfTime => write!(
                text,
                "The solver reached its time limit at {share:.0}% of solver step {}. It tried the next part of the load many times without coming closer to equilibrium.",
                self.solver_step
            ),
        }?;
        if let Some(found) = &self.remaining_force {
            write!(
                text,
                " The largest force without balance is {:.3e} N along {} at {}.",
                found.force_n,
                found.axis,
                place(found.at_m)
            )?;
        }
        if let Some(found) = &self.changing_contact {
            write!(
                text,
                " Contact {} opens and closes there: it used between {} and {} contact points in the last tries.",
                found.contact, found.fewest_points, found.most_points
            )?;
        }
        if let Some(found) = &self.folding_element {
            write!(
                text,
                " Element {} at {} is about to fold.",
                found.element,
                place(found.at_m)
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECK: &str = "*NODE\n1,0,0,0\n2,1,0,0\n3,1,1,0\n4,0,1,0\n5,0,0,1\n6,1,0,1\n7,1,1,1\n8,0,1,1\n9,0,0,5\n10,1,0,5\n11,1,1,5\n12,0,1,5\n13,0,0,6\n14,1,0,6\n15,1,1,6\n16,0,1,6\n*ELEMENT,TYPE=C3D8,ELSET=A\n1,1,2,3,4,5,6,7,8\n2,9,10,11,12,13,14,15,16\n*SURFACE,NAME=_C0S,TYPE=ELEMENT\n1,S1\n*SURFACE,NAME=_C0M,TYPE=ELEMENT\n1,S2\n*SURFACE,NAME=_C1S,TYPE=ELEMENT\n2,S1\n*SURFACE,NAME=_C1M,TYPE=ELEMENT\n2,S2\n*CONTACT PAIR,INTERACTION=I,TYPE=SURFACE TO SURFACE\n_C0S,_C0M\n*CONTACT PAIR,INTERACTION=I,TYPE=SURFACE TO SURFACE\n_C1S,_C1M\n*STEP\n";
    const LOG: &str = " Number of contact spring elements=508\n largest residual force= 60208.698673 in node 13 and dof 1\n largest increment of disp= 1.0e-03\n Number of contact spring elements=700\n largest residual force= 1601.070414 in node 14 and dof 3\n largest increment of disp= 1.0e-03\n *ERROR: increment size smaller than minimum\n";
    const STATUS: &str = "SUMMARY OF JOB INFORMATION\n  STEP      INC     ATT  ITRS     TOT TIME     STEP TIME      INC TIME\n     1          2     2     3  0.312500E+00  0.312500E+00  0.625000E-01\n     1          3     1U    7  0.312500E+00  0.312500E+00  0.625000E-01\n";

    fn files<'a>(log: &'a str, fields: &'a str) -> StoppedFiles<'a> {
        StoppedFiles {
            deck: DECK,
            log,
            status: STATUS,
            fields,
            is_out_of_time: false,
        }
    }

    #[test]
    fn the_time_limit_tells_progress_from_swinging() {
        let after = |tries: usize| {
            let log = format!("iteration {tries}\n{}", LOG.replace("*ERROR", ""));
            let log = log.replace("increment size smaller than minimum", "");
            let stopped = StoppedFiles {
                is_out_of_time: true,
                ..files(&log, "")
            };
            diagnose(&stopped, |_| None)
        };
        assert_eq!(after(9).unwrap().cause, StopCause::OutOfTime);
        let swings = after(48).unwrap();
        assert_eq!(swings.cause, StopCause::SwingsUntilOutOfTime);
        assert!(swings.remaining_force.is_some());
        assert!(swings.finer_place().is_none());
        let silent = StoppedFiles {
            is_out_of_time: true,
            ..files("", "")
        };
        assert!(diagnose(&silent, |_| None).is_none());
    }

    #[test]
    fn a_stop_names_the_place_the_contact_and_the_load_reached() {
        let names = |index: usize| ["seat", "lid"].get(index).map(|name| (*name).to_owned());
        let found = diagnose(&files(LOG, ""), names).unwrap();
        assert_eq!(found.cause, StopCause::NoEquilibrium);
        assert_eq!((found.solver_step, found.load_reached), (1, 0.3125));
        let force = found.remaining_force.as_ref().unwrap();
        assert_eq!((force.axis, force.at_m), ('z', [1., 0., 6.]));
        let finer = found.finer_place().unwrap();
        assert_eq!(finer.at_m, [1., 0., 6.]);
        assert!((finer.size_m - 0.5).abs() < 1e-12);
        let contact = found.changing_contact.as_ref().unwrap();
        assert_eq!(contact.contact, "lid");
        assert_eq!((contact.fewest_points, contact.most_points), (508, 700));
        assert_eq!(found.folding_element, None);
        assert!(diagnose(&files(" Job finished\n", ""), names).is_none());
        let away = LOG.replace("disp= 1.0e-03", "disp= 4.9e+08");
        let found = diagnose(&files(&away, ""), names).unwrap();
        assert_eq!(found.cause, StopCause::RunsAway);
        assert_eq!(found.finer_place(), None);
    }

    #[test]
    fn the_element_that_folds_is_found_from_the_last_shape() {
        let mut fields = String::from(" -4  DISP        4    1\n");
        for node in 1..=16 {
            let down = if (13..=16).contains(&node) { -1.05 } else { 0. };
            fields.push_str(&format!(
                " -1{node:>10}{:>12.5E}{:>12.5E}{down:>12.5E}\n",
                0., 0.
            ));
        }
        fields.push_str(" -3\n");
        let found = diagnose(&files(LOG, &fields), |_| None).unwrap();
        let element = found.folding_element.unwrap();
        assert_eq!(element.element, 2);
        assert!(element.shape_now < 0. && element.shape_before > 0.99);
    }
}
