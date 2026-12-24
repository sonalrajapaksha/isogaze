use super::{
    SolidModel, deck, modes,
    outputs::{stress_component, vector_component},
    results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, calculix,
    connector::{Connector, ConnectorResult},
    faces::integrate,
    general::{
        Analysis, ConditionKind, DisplacementTheory, Hardening, Increments, Plastic, Quantity, Step,
    },
    general_evidence::{AnalysisEvidence, GeneralEvidence, NonlinearEvidence, StepEvidence},
    geometry::*,
    solid::Elements,
    solid_mesh::{SolidMesh, SolidSurface, side_nodes},
    verification::ResultSources,
};
use isogaze_verify::{
    Capability, Conditions, MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_element_mesh,
        nonlinear::{
            NonlinearLimits, StepBalance, StrainRange, bend_within_element, elastic_strain,
            element_distortion, small_theory, step_force_balance, strain_within_curve,
        },
        solver_finished,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    path::Path,
};

const LIMITS: NonlinearLimits = NonlinearLimits {
    force_balance_relative: 5e-3,
    bend_within_element: 0.03,
    elastic_strain: 0.02,
    small_theory_displacement_to_size: 0.1,
    small_theory_plastic_strain: 0.05,
};
const DEFAULT_INCREMENTS: Increments = Increments {
    first: 0.1,
    smallest: 1e-4,
    largest: 0.2,
    limit: 200,
};
const PURE_BENDING: f64 = 1e-9;
const BACK_BEFORE_RELEASE: f64 = 0.999;
const HEXAHEDRON_SIDE_COUNT: usize = 6;

struct SidePressure {
    element: usize,
    side: usize,
    pressure_pa: f64,
}

struct StepState {
    evidence: StepEvidence,
    displacement: Vec<Vector>,
    stress: Vec<[f64; 6]>,
    plastic_strain: Option<Vec<f64>>,
    reaction: BTreeMap<usize, Vector>,
}

#[derive(Debug)]
pub(crate) struct Nonlinear {
    model: SolidModel,
}

impl Nonlinear {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let connector = Self {
            model: SolidModel::new(case, mesh),
        };
        for step in case.steps() {
            connector.model.require_held_bodies(step)?;
            connector.bending_pressures(step)?;
        }
        connector.model.require_places()?;
        connector.require_more_than_a_single_row()?;
        Ok(connector)
    }

    fn is_plastic(&self) -> bool {
        self.model.case.capability() == Capability::MetalPlasticity
    }

    fn is_large(&self) -> bool {
        self.model.case.steps().iter().any(|step| {
            matches!(
                step.analysis,
                Analysis::Static {
                    displacement: DisplacementTheory::Large,
                    ..
                }
            )
        })
    }

    fn with_fixed_direction(&self, step: &Step) -> Step {
        let mut step = step.clone();
        if self.is_large() {
            step.conditions
                .retain(|condition| !matches!(condition.kind, ConditionKind::Moment { .. }));
        }
        step
    }

    fn bending_pressures(&self, step: &Step) -> Result<Vec<SidePressure>, CaseError> {
        if !self.is_large() {
            return Ok(Vec::new());
        }
        let mut pressures = Vec::new();
        for (surface, condition) in self.model.on_surfaces(step) {
            if let ConditionKind::Moment { vector_n_m } = condition.kind {
                pressures.extend(self.bending_on(surface, vector_n_m)?);
            }
        }
        Ok(pressures)
    }

    fn bending_on(
        &self,
        surface: &SolidSurface,
        moment: Vector,
    ) -> Result<Vec<SidePressure>, CaseError> {
        let refuse = |detail: &str| CaseError::InvalidStep {
            step: format!("the moment on region {}", surface.name),
            detail: detail.into(),
        };
        let normal = unit(surface.measure.outward_area)
            .ok_or_else(|| refuse("the face has no single direction"))?;
        if dot(normal, moment).abs() > PURE_BENDING * norm(moment) {
            return Err(refuse(
                "with large displacement a moment can only bend, so it must lie in the plane of its face. A twisting moment is not supported",
            ));
        }
        let sides: Vec<_> = surface
            .sides
            .iter()
            .map(|&(element, side)| {
                let mut area = [0.; 3];
                let mut first_moment = [0.; 3];
                integrate(
                    &self.model.mesh.points,
                    &side_nodes(&self.model.mesh.elements, element, side),
                    |point| {
                        area = add(area, point.area);
                        first_moment =
                            add(first_moment, scale(point.position, dot(point.area, normal)));
                    },
                );
                let arm = subtract(
                    scale(first_moment, 1. / dot(area, normal)),
                    surface.measure.centroid,
                );
                (element, side, norm(area), arm)
            })
            .collect();
        let along = unit(moment).expect("a parsed moment is not zero");
        let across = cross(normal, along);
        let second = |a: Vector, b: Vector| {
            sides
                .iter()
                .map(|(_, _, area, arm)| area * dot(*arm, a) * dot(*arm, b))
                .sum::<f64>()
        };
        let [aa, ac, cc] = [
            second(across, across),
            second(across, along),
            second(along, along),
        ];
        let whole_area = norm(surface.measure.outward_area);
        if aa <= PURE_BENDING * whole_area * whole_area {
            return Err(refuse(
                "one element over the height of the face cannot carry a moment. Use at least two",
            ));
        }
        let determinant = aa * cc - ac * ac;
        let (slope, tilt) = if ac.abs() <= PURE_BENDING * aa {
            (1. / aa, 0.)
        } else {
            (cc / determinant, -ac / determinant)
        };
        if !(slope.is_finite() && tilt.is_finite()) {
            return Err(refuse("the elements on the face cannot carry this moment"));
        }
        Ok(sides
            .iter()
            .map(|(element, side, _, arm)| SidePressure {
                element: *element,
                side: *side,
                pressure_pa: -norm(moment) * (slope * dot(*arm, across) + tilt * dot(*arm, along)),
            })
            .collect())
    }

    fn releases_a_region(&self, before: &Step, step: &Step) -> bool {
        let held = |step: &Step| -> BTreeSet<(usize, usize)> {
            self.model
                .held_axes(step)
                .into_iter()
                .flat_map(|(node, axes)| {
                    (0..3)
                        .filter(move |&axis| axes[axis])
                        .map(move |axis| (node, axis))
                })
                .collect()
        };
        !held(before).is_subset(&held(step))
    }

    fn solver_steps(&self) -> Vec<(bool, &Step)> {
        let steps = self.model.case.steps();
        let mut all = vec![(false, &steps[0])];
        for pair in steps.windows(2) {
            if self.is_plastic() && self.releases_a_region(&pair[0], &pair[1]) {
                all.push((true, &pair[0]));
            }
            all.push((false, &pair[1]));
        }
        all
    }

    fn header(&self, step: &Step) -> String {
        let increments = match step.analysis {
            Analysis::Static { increments, .. } => increments,
            _ => unreachable!("a nonlinear case has only static steps"),
        }
        .unwrap_or(DEFAULT_INCREMENTS);
        format!(
            "*STEP{},INC={}\n*STATIC{}\n{:.10e},1.,{:.10e},{:.10e}\n",
            if self.is_large() { ",NLGEOM" } else { "" },
            increments.limit,
            deck::equation_solver(&self.model),
            increments.first,
            increments.smallest,
            increments.largest,
        )
    }

    fn requests(&self) -> &'static str {
        if self.is_plastic() {
            "*NODE FILE,FREQUENCY=100000\nU,RF\n*EL FILE,FREQUENCY=100000\nS,PEEQ\n*END STEP\n"
        } else {
            "*NODE FILE,FREQUENCY=100000\nU,RF\n*EL FILE,FREQUENCY=100000\nS\n*END STEP\n"
        }
    }

    fn fully_integrated(&self) -> BTreeSet<usize> {
        self.model
            .case
            .steps()
            .iter()
            .flat_map(|step| {
                self.bending_pressures(step)
                    .expect("the moments were checked before the solve")
            })
            .map(|pressure| pressure.element)
            .collect()
    }

    fn require_more_than_a_single_row(&self) -> Result<(), CaseError> {
        let mesh = &self.model.mesh;
        if !matches!(mesh.elements, Elements::QuadraticHexahedra(_)) {
            return Ok(());
        }
        let mut owners: BTreeMap<Vec<usize>, Vec<usize>> = BTreeMap::new();
        for element in 0..mesh.elements.len() {
            for side in 0..HEXAHEDRON_SIDE_COUNT {
                let mut corners = side_nodes(&mesh.elements, element, side)[..4].to_vec();
                corners.sort_unstable();
                owners.entry(corners).or_default().push(element);
            }
        }
        let mut shared: Vec<Vec<&[usize]>> = vec![Vec::new(); mesh.elements.len()];
        for (corners, elements) in owners.iter().filter(|(_, elements)| elements.len() > 1) {
            for &element in elements {
                shared[element].push(corners);
            }
        }
        let is_in_a_single_row = |sides: &Vec<&[usize]>| match sides[..] {
            [] | [_] => true,
            [one, other] => one.iter().all(|corner| !other.contains(corner)),
            _ => false,
        };
        if shared.iter().any(is_in_a_single_row) {
            return Err(CaseError::UnsupportedAnalysis(
                "a nonlinear step on a single row of hexahedra. Such a row can deform without resistance. Use at least two elements across the section in one direction. The step on a single row".into(),
            ));
        }
        Ok(())
    }

    fn applied(&self, step: &Step, shape: &[Vector]) -> BTreeMap<usize, Vector> {
        let dead = self.with_fixed_direction(step);
        let mut forces = self.model.nodal_forces(&dead);
        let mut push = |element: usize, side: usize, pressure_pa: f64| {
            let face = side_nodes(&self.model.mesh.elements, element, side);
            integrate(shape, &face, |point| {
                for (&node, value) in face.iter().zip(point.shape) {
                    let total = forces.entry(node).or_default();
                    *total = add(*total, scale(point.area, -pressure_pa * value));
                }
            });
        };
        for pressed in self.model.pressures(&dead) {
            for &(element, side) in &pressed.surface.sides {
                push(element, side, pressed.pressure_pa);
            }
        }
        for pressure in self
            .bending_pressures(step)
            .expect("the moments were checked before the solve")
        {
            push(pressure.element, pressure.side, pressure.pressure_pa);
        }
        forces
    }

    fn deformed(&self, displacement: &[Vector]) -> Vec<Vector> {
        self.model
            .mesh
            .points
            .iter()
            .zip(displacement)
            .map(|(&point, &movement)| add(point, movement))
            .collect()
    }

    fn state(
        &self,
        step: &Step,
        solver_step: usize,
        blocks: &modes::Blocks,
        increments: u32,
    ) -> Result<StepState, SolveError> {
        let model = &self.model;
        let points = model.mesh.points.len();
        let block = |field| blocks.nth(field, solver_step);
        let displacement = results::vectors(block("DISP")?, "DISP", points)?;
        let internal = results::vectors(block("FORC")?, "FORC", points)?;
        let stress = results::tensors(block("STRESS")?, points)?;
        let plastic_strain = if self.is_plastic() {
            Some(calculix::read_field(block("PE")?, "PE", 1, points)?)
        } else {
            None
        };
        let applied = if self.is_large() {
            self.applied(step, &self.deformed(&displacement))
        } else {
            self.applied(step, &model.mesh.points)
        };
        let reaction: BTreeMap<usize, Vector> = model
            .held_axes(step)
            .into_iter()
            .map(|(node, axes)| {
                let load = applied.get(&node).copied().unwrap_or_default();
                let force = std::array::from_fn(|axis| {
                    if axes[axis] {
                        internal[node][axis] - load[axis]
                    } else {
                        0.
                    }
                });
                (node, force)
            })
            .collect();
        let total = |forces: &BTreeMap<usize, Vector>| {
            forces.values().fold([0.; 3], |sum, &force| add(sum, force))
        };
        let evidence = StepEvidence {
            step: step.name.to_string(),
            increments,
            applied_force_n: total(&applied),
            reaction_force_n: total(&reaction),
            force_scale_n: model.largest_region_force(step, |node| {
                reaction.get(&node).copied().unwrap_or_default()
            }),
            maximum_displacement_m: displacement.iter().map(|&u| norm(u)).fold(0., f64::max),
            bend_within_element: self.bend_within_element(&displacement),
            maximum_von_mises_stress_pa: self
                .largest_in_bodies(|node| results::von_mises(stress[node])),
            maximum_plastic_strain: plastic_strain
                .as_ref()
                .map(|strain| self.largest_in_bodies(|node| strain[node])),
        };
        Ok(StepState {
            evidence,
            displacement,
            stress,
            plastic_strain,
            reaction,
        })
    }

    fn largest_in_bodies(&self, value: impl Fn(usize) -> f64) -> BTreeMap<String, f64> {
        let elements: Vec<_> = self.model.mesh.elements.iter().collect();
        self.model
            .case
            .bodies()
            .iter()
            .zip(&self.model.bodies)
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

    fn bend_within_element(&self, displacement: &[Vector]) -> f64 {
        let points = &self.model.mesh.points;
        modes::edges(&self.model.mesh.elements)
            .map(|[start, end, middle]| {
                let straight = midpoint(displacement[start], displacement[end]);
                norm(subtract(displacement[middle], straight))
                    / norm(subtract(points[end], points[start]))
            })
            .fold(0., f64::max)
    }

    fn strain_ranges(&self, found: &NonlinearEvidence) -> Vec<StrainRange> {
        let case = &self.model.case;
        case.bodies()
            .iter()
            .map(|body| {
                let material = case.material_of(body);
                let curve = material
                    .plastic
                    .as_ref()
                    .filter(|law| law.curve.len() > 1)
                    .and_then(|law| law.curve.last())
                    .map(|point| point.plastic_strain);
                let record = material
                    .origin
                    .as_ref()
                    .and_then(|origin| origin.valid?.plastic_strain)
                    .map(|[_, last]| last);
                StrainRange {
                    reached: found
                        .steps
                        .iter()
                        .filter_map(|step| {
                            step.maximum_plastic_strain
                                .as_ref()?
                                .get(body.name.as_str())
                                .copied()
                        })
                        .fold(0., f64::max),
                    measured_up_to: curve.into_iter().chain(record).reduce(f64::min),
                }
            })
            .collect()
    }

    fn elastic_strain(&self, found: &NonlinearEvidence) -> f64 {
        let case = &self.model.case;
        found
            .steps
            .iter()
            .flat_map(|step| {
                case.bodies().iter().map(|body| {
                    let stress = step.maximum_von_mises_stress_pa.get(body.name.as_str());
                    let law = case.material_of(body).elastic;
                    stress
                        .zip(law)
                        .map_or(f64::INFINITY, |(stress, law)| stress / law.young_modulus_pa)
                })
            })
            .fold(0., f64::max)
    }
}

fn plastic_cards(law: &Plastic) -> String {
    let mut cards = String::from(match law.hardening {
        Hardening::Isotropic => "*PLASTIC\n",
        Hardening::Kinematic => "*PLASTIC,HARDENING=KINEMATIC\n",
    });
    for point in &law.curve {
        writeln!(
            cards,
            "{:.10e},{:.10e}",
            point.true_stress_pa, point.plastic_strain
        )
        .unwrap();
    }
    cards
}

fn increments_of(status: &str) -> BTreeMap<u32, u32> {
    let mut found = BTreeMap::new();
    for line in status.lines() {
        let mut words = line.split_whitespace();
        let (Some(step), Some(_), Some(attempt)) = (words.next(), words.next(), words.next())
        else {
            continue;
        };
        if let Ok(step) = step.parse()
            && attempt.parse::<u32>().is_ok()
        {
            *found.entry(step).or_default() += 1;
        }
    }
    found
}

impl Connector for Nonlinear {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let model = &self.model;
        let mut text = deck::model_with(
            model,
            deck::MaterialCards::default(),
            &self.fully_integrated(),
            |material| material.plastic.as_ref().map(plastic_cards),
        );
        let mut supports = BTreeMap::new();
        for step in model.case.steps() {
            for support in model.supports(step) {
                supports.insert(support.name.clone(), support);
            }
        }
        deck::node_sets(
            &mut text,
            model,
            &supports.into_values().collect::<Vec<_>>(),
        );
        for (index, (steps_back, step)) in self.solver_steps().into_iter().enumerate() {
            if steps_back {
                text.push_str(&format!(
                    "*STEP{}\n*STATIC{}\n1.,1.\n",
                    if self.is_large() { ",NLGEOM" } else { "" },
                    deck::equation_solver(model)
                ));
                deck::part_of_displacements(&mut text, model, step, BACK_BEFORE_RELEASE);
                text.push_str(self.requests());
                continue;
            }
            text.push_str(&self.header(step));
            if index > 0 {
                text.push_str("*BOUNDARY,OP=NEW\n*CLOAD,OP=NEW\n*DLOAD,OP=NEW\n");
            }
            deck::fixed(&mut text, &model.supports(step));
            deck::displacements(&mut text, model, step);
            deck::loads(&mut text, model, &self.with_fixed_direction(step));
            let bending = self.bending_pressures(step)?;
            if !bending.is_empty() {
                text.push_str("*DLOAD\n");
            }
            for pressure in bending {
                writeln!(
                    text,
                    "{},P{},{:.10e}",
                    pressure.element + 1,
                    pressure.side + 1,
                    pressure.pressure_pa
                )
                .unwrap();
            }
            text.push_str(self.requests());
        }
        deck::save(&text, directory)
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(
            log,
            "load. It is too large for the structure, or it needs smaller increments",
        )?;
        let model = &self.model;
        let blocks = modes::Blocks::read(work)?;
        let increments = increments_of(&std::fs::read_to_string(work.join("beam.sta"))?);
        let states: Vec<StepState> = self
            .solver_steps()
            .into_iter()
            .enumerate()
            .filter(|(_, (steps_back, _))| !steps_back)
            .map(|(index, (_, step))| {
                let count = increments.get(&(index as u32 + 1)).copied().unwrap_or(0);
                self.state(step, index, &blocks, count)
            })
            .collect::<Result<_, _>>()?;
        let outputs = model.outputs(|output| {
            let step = model.case.step_of(output);
            let state = model
                .case
                .steps()
                .iter()
                .zip(&states)
                .find(|(other, _)| other.name == step.name)
                .map(|(_, state)| state)
                .expect("each step of the case has a state");
            match &output.quantity {
                Quantity::Displacement { place, component } => model.at(place, |node| {
                    vector_component(*component, state.displacement[node])
                }),
                Quantity::Stress { place, component } => model.at(place, |node| {
                    stress_component(*component, state.stress[node])
                }),
                Quantity::PlasticStrain { place } => model.at(place, |node| {
                    state
                        .plastic_strain
                        .as_ref()
                        .map_or(f64::NAN, |strain| strain[node])
                }),
                Quantity::ReactionForce { region, component } => {
                    let total = model
                        .mesh
                        .surface(region)?
                        .measure
                        .nodes
                        .iter()
                        .filter_map(|node| state.reaction.get(node))
                        .fold([0.; 3], |sum, &force| add(sum, force));
                    Ok(vector_component(*component, total))
                }
                other => unreachable!("a parsed static case has no output {other:?}"),
            }
        })?;
        let last = states.last().expect("a case has a step");
        let mut fields = vec![
            results::point_field("displacement_m", &last.displacement),
            results::point_field("stress_pa", &last.stress),
        ];
        if let Some(strain) = &last.plastic_strain {
            let strain: Vec<[f64; 1]> = strain.iter().map(|&value| [value]).collect();
            fields.push(results::point_field("plastic_strain", &strain));
        }
        let evidence = NonlinearEvidence {
            deformed_mesh: calculix::mesh_quality(
                &self.deformed(&last.displacement),
                &model.mesh.elements,
            ),
            steps: states.into_iter().map(|state| state.evidence).collect(),
        };
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::Nonlinear(evidence),
            },
            sources: ResultSources::calculix(work)?,
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Nonlinear(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let model = &self.model;
        let balances: Vec<StepBalance> = found
            .steps
            .iter()
            .map(|step| StepBalance {
                applied_n: step.applied_force_n,
                reaction_n: step.reaction_force_n,
                scale_n: step.force_scale_n,
            })
            .collect();
        let largest =
            |value: fn(&StepEvidence) -> f64| found.steps.iter().map(value).fold(0., f64::max);
        let mut checks = vec![
            solver_finished(
                results::finished(&solution.log),
                "CalculiX did not reach the full load.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            step_force_balance(&balances, &LIMITS)?,
            element_distortion(found.deformed_mesh, &model.mesh_limits())?,
            bend_within_element(largest(|step| step.bend_within_element), &LIMITS)?,
        ];
        if self.is_plastic() {
            let ranges = self.strain_ranges(found);
            checks.push(strain_within_curve(&ranges)?);
            checks.push(small_theory(
                largest(|step| step.maximum_displacement_m) / model.extent_m(),
                ranges.iter().map(|range| range.reached).fold(0., f64::max),
                !self.is_large(),
                &LIMITS,
            )?);
        } else {
            checks.push(elastic_strain(self.elastic_strain(found), &LIMITS)?);
        }
        checks.push(expected_values(
            &model.case.expected_values(&evidence.outputs),
        )?);
        Ok(checks)
    }

    fn conditions(&self) -> Conditions {
        conditions::known(&self.model)
    }

    fn reached(&self, evidence: &GeneralEvidence) -> Parameters {
        conditions::reached(&self.model, evidence)
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!(LIMITS)
    }

    fn limitations(&self) -> Vec<String> {
        let mut limitations = vec!["The checks do not compare the work of the loads with the stored and dissipated energy.".into()];
        if self.is_plastic() {
            limitations.push("When a step releases a region, the load leaves it at once. If the material yields again in the other direction during the release, use several steps with a displacement instead.".into());
        }
        limitations
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        self.model.mesh_quality()
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.model.mesh_failures()
    }
}

#[cfg(test)]
mod tests {
    use super::increments_of;

    #[test]
    fn only_accepted_increments_are_counted() {
        let status = "SUMMARY OF JOB INFORMATION\n  STEP      INC     ATT  ITRS     TOT TIME     STEP TIME      INC TIME\n     1          1     1     2  0.100000E+00  0.100000E+00  0.100000E+00\n     1          2     1U    4  0.100000E+00  0.100000E+00  0.100000E+00\n     1          2     2     3  0.125000E+00  0.125000E+00  0.250000E-01\n     2          1     1     2  0.120000E+01  0.200000E+00  0.200000E+00\n";
        assert_eq!(increments_of(status), [(1, 2), (2, 1)].into());
    }
}
