use super::result_size::StoredFields;
use super::{
    SolidModel, deck, modes,
    outputs::{stress_component, vector_component},
    results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver, calculix,
    connector::{Connector, ConnectorResult},
    faces::integrate,
    general::{Analysis, ConditionKind, DisplacementTheory, Increments, Plastic, Quantity, Step},
    general_evidence::{AnalysisEvidence, GeneralEvidence, NonlinearEvidence, StepEvidence},
    geometry::*,
    solid::Elements,
    solid_mesh::{SolidMesh, side_nodes},
    verification::ResultSources,
};
use isogaze_verify::{
    Capability, Conditions, MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_element_mesh, moment_balance,
        nonlinear::{
            NonlinearLimits, StepBalance, StrainRange, bend_within_element, elastic_strain,
            element_distortion, small_theory, step_force_balance, strain_within_curve,
        },
        solver_finished,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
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
const BACK_BEFORE_RELEASE: f64 = 0.999;
const EQUILIBRIUM_TOLERANCE: &str = "*CONTROLS,PARAMETERS=FIELD\n1e-4,1e-2,,,1e-4\n";
const HEXAHEDRON_SIDE_COUNT: usize = 6;

type NonlinearFields = (Vec<Vector>, Vec<[f64; 6]>, Vec<Vector>, Option<Vec<f64>>);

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
        }
        connector.model.require_places()?;
        for output in case.outputs() {
            if matches!(output.quantity, Quantity::CylinderStrength { .. }) {
                connector.model.cylinder_strength(&output.quantity)?;
            }
        }
        connector.require_loads_without_moments()?;
        connector.require_more_than_a_single_row()?;
        Ok(connector)
    }

    fn is_plastic(&self) -> bool {
        matches!(
            self.model.case.capability(),
            Capability::MetalPlasticity | Capability::DuctileGrowth | Capability::LimitPressure
        )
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

    fn require_loads_without_moments(&self) -> Result<(), CaseError> {
        let has_moment = |step: &Step| {
            step.conditions
                .iter()
                .any(|condition| matches!(condition.kind, ConditionKind::Moment { .. }))
        };
        if self.is_large() && self.model.case.steps().iter().any(has_moment) {
            return Err(CaseError::UnsupportedAnalysis(
                "a moment in a step with large displacement. The solver can stop before the part is in equilibrium. Use a force or a displacement. A moment in such a step".into(),
            ));
        }
        Ok(())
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
        let mut forces = self.model.nodal_forces(step);
        for pressed in self.model.pressures(step) {
            for &(element, side) in &pressed.surface.sides {
                let face = side_nodes(&self.model.mesh.elements, element, side);
                integrate(shape, &face, |point| {
                    for (&node, value) in face.iter().zip(point.shape) {
                        let total = forces.entry(node).or_default();
                        *total = add(*total, scale(point.area, -pressed.pressure_pa * value));
                    }
                });
            }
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
        self.field_state(
            step,
            increments,
            (displacement, stress, internal, plastic_strain),
            false,
        )
    }

    fn field_state(
        &self,
        step: &Step,
        increments: u32,
        data: NonlinearFields,
        reactions: bool,
    ) -> Result<StepState, SolveError> {
        let model = &self.model;
        let (displacement, stress, internal, plastic_strain) = data;
        if displacement.len() != model.mesh.points.len()
            || internal.len() != displacement.len()
            || stress.len() != displacement.len()
            || plastic_strain
                .as_ref()
                .is_some_and(|v| v.len() != displacement.len())
        {
            return Err(SolveError::Failed(
                "The nonlinear result has incomplete nodal fields.".into(),
            ));
        }
        let shape = if self.is_large() {
            self.deformed(&displacement)
        } else {
            model.mesh.points.clone()
        };
        let applied = self.applied(step, &shape);
        let reaction: BTreeMap<usize, Vector> = model
            .held_axes(step)
            .into_iter()
            .map(|(node, axes)| {
                let load = applied.get(&node).copied().unwrap_or_default();
                let force = std::array::from_fn(|axis| {
                    if axes[axis] {
                        internal[node][axis] - if reactions { 0. } else { load[axis] }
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
        let force_scale_n = model.largest_region_force(step, |node| {
            reaction.get(&node).copied().unwrap_or_default()
        });
        let evidence = StepEvidence {
            step: step.name.to_string(),
            increments,
            applied_force_n: total(&applied),
            reaction_force_n: total(&reaction),
            force_scale_n,
            moment_balance: model.moment_balance(&shape, &applied, &reaction, force_scale_n),
            maximum_displacement_m: displacement.iter().map(|&u| norm(u)).fold(0., f64::max),
            bend_within_element: self.bend_within_element(&displacement),
            maximum_von_mises_stress_pa: self
                .model
                .largest_in_bodies(|node| results::von_mises(stress[node])),
            maximum_plastic_strain: plastic_strain
                .as_ref()
                .map(|strain| self.model.largest_in_bodies(|node| strain[node])),
        };
        Ok(StepState {
            evidence,
            displacement,
            stress,
            plastic_strain,
            reaction,
        })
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
    let mut cards = String::new();
    super::material_cards::write_plastic_cards(&mut cards, law);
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

impl Nonlinear {
    fn aster_increments(&self) -> Result<u32, SolveError> {
        let case = &self.model.case;
        let step = &case.steps()[0];
        let Analysis::Static { increments, .. } = step.analysis else {
            return Err(SolveError::Unsupported(
                "Select a static step for nonlinear Code_Aster.".into(),
            ));
        };
        if case.steps().len() != 1
            || self.is_large() == self.is_plastic()
            || !matches!(
                case.capability(),
                Capability::MetalPlasticity | Capability::LargeDisplacement
            )
            || !self.model.pressures(step).is_empty()
            || step.conditions.iter().any(|c| {
                !matches!(
                    c.kind,
                    ConditionKind::Fixed { .. }
                        | ConditionKind::Free
                        | ConditionKind::SurfaceForce { .. }
                )
            })
        {
            return Err(SolveError::Unsupported("Use one monotonic surface force step with fixed supports and either small-strain isotropic plasticity or finite elastic kinematics in Code_Aster.".into()));
        }
        let controls = increments.unwrap_or(DEFAULT_INCREMENTS);
        let count = (1. / controls.first.min(controls.largest)).ceil() as u32;
        if count == 0 || count > controls.limit || 1. / f64::from(count) < controls.smallest {
            return Err(SolveError::Unsupported(
                "Choose a uniform increment count inside the requested bounds for Code_Aster."
                    .into(),
            ));
        }
        Ok(count)
    }

    fn finish(
        &self,
        generation: u64,
        states: Vec<StepState>,
        sources: ResultSources,
    ) -> Result<ConnectorResult, SolveError> {
        let model = &self.model;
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
                Quantity::VoidGrowth { place, critical_radius_ratio } => {
                    let equivalent = state.plastic_strain.as_ref().ok_or_else(||CaseError::InvalidStep {
                        step: step.name.to_string(),
                        detail:"Select an isotropic metal plasticity model to evaluate void growth.".into()
                    })?;
                    let weights=model.weights(place)?;
                    let values=weights.keys().map(|&node| {
                        let index=void_growth(state.stress[node],equivalent[node],*critical_radius_ratio).ok_or_else(||CaseError::InvalidStep {
                            step:step.name.to_string(),
                            detail:"Void growth requires tensile triaxiality between zero and three. Check the loading direction and use a different law for compression or shear.".into()
                        })?;
                        Ok((node,index))
                    }).collect::<Result<BTreeMap<_,_>,CaseError>>()?;
                    model.at(place,|node|values[&node])
                }
                Quantity::CylinderStrength { .. } => model.cylinder_strength(&output.quantity),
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
            sources,
        })
    }
}

impl Connector for Nonlinear {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let model = &self.model;
        let mut text = deck::model_with(model, deck::MaterialCards::default(), |material| {
            material.plastic.as_ref().map(plastic_cards)
        });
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
            text.push_str(EQUILIBRIUM_TOLERANCE);
            deck::fixed(&mut text, &model.supports(step));
            deck::displacements(&mut text, model, step);
            deck::loads(&mut text, model, step);
            text.push_str(self.requests());
        }
        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                movements: 1,
                values_per_point: 6 + u32::from(self.is_plastic()),
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(
            log,
            "load. It is too large for the structure, or it needs smaller increments",
        )?;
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
        self.finish(generation, states, ResultSources::calculix(work)?)
    }

    fn write_aster(&self, directory: &Path) -> Result<&'static str, SolveError> {
        self.aster_increments()
            .and_then(|count| super::aster::write_step(&self.model, directory, None, Some(count)))
    }

    fn read_aster(
        &self,
        work: &Path,
        log: &str,
        generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        let (data, sources) = super::aster::read::<NonlinearFields>(work, log)?;
        let state = self.field_state(
            &self.model.case.steps()[0],
            self.aster_increments()?,
            data,
            true,
        )?;
        self.finish(generation, vec![state], sources)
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
        let moments: Vec<_> = found.steps.iter().map(|step| step.moment_balance).collect();
        let largest =
            |value: fn(&StepEvidence) -> f64| found.steps.iter().map(value).fold(0., f64::max);
        let mut checks = vec![
            solver_finished(
                results::finished(&solution.log),
                "CalculiX did not reach the full load.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            step_force_balance(&balances, &LIMITS)?,
            moment_balance("nonlinear.moment-balance", &moments)?,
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

fn void_growth(stress: [f64; 6], plastic_strain: f64, critical_radius_ratio: f64) -> Option<f64> {
    if !plastic_strain.is_finite()
        || plastic_strain < 0.
        || critical_radius_ratio <= 1.
        || !critical_radius_ratio.is_finite()
    {
        return None;
    }
    if plastic_strain == 0. {
        return Some(0.);
    }
    let mean = (stress[0] + stress[1] + stress[2]) / 3.;
    let triaxiality = mean / results::von_mises(stress);
    if triaxiality <= 0. || triaxiality > 3. || !triaxiality.is_finite() {
        return None;
    }
    let index = 0.283 * (1.5 * triaxiality).exp() * plastic_strain / critical_radius_ratio.ln();
    index.is_finite().then_some(index)
}

#[cfg(test)]
mod growth_tests {
    use super::void_growth;

    #[test]
    fn uniaxial_tension_opens_voids_and_compression_requires_a_different_law() {
        let growth = void_growth([200e6, 0., 0., 0., 0., 0.], 0.01, 2.).unwrap();
        assert!((growth - 0.283 * std::f64::consts::E.sqrt() * 0.01 / 2_f64.ln()).abs() < 1e-12);
        assert_eq!(void_growth([-200e6, 0., 0., 0., 0., 0.], 0.01, 2.), None);
    }
}
