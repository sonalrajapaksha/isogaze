use super::{
    SolidModel, deck,
    material_cards::{check_hyperelastic_drucker_stability, write_model_with_materials},
    modes,
    outputs::{strain_component, stress_component, vector_component},
    result_size::StoredFields,
    results,
};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver, calculix,
    connector::{Connector, ConnectorResult},
    faces::integrate,
    general::{
        Analysis, ConditionKind, DisplacementTheory, Increments, Quantity, Step, Target,
        UserLawSource,
    },
    general_evidence::{
        AnalysisEvidence, GeneralEvidence, NonlinearEvidence, StaticEvidence, StepEvidence,
    },
    geometry::*,
    solid::Elements,
    solid_analysis::conditions::{self, Parameters},
    solid_mesh::{SolidMesh, side_nodes},
    verification::ResultSources,
};
use isogaze_verify::{
    Capability, Conditions, MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_element_mesh,
        materials::{
            creep_time_resolution, elastic_stability, hyperelastic_stability, user_material_sandbox,
        },
        moment_balance,
        nonlinear::{NonlinearLimits, StepBalance, element_distortion, step_force_balance},
        solver_finished,
        statics::{StaticLimits, force_balance, small_displacement},
    },
};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

const STATIC_LIMITS: StaticLimits = StaticLimits {
    force_balance_relative: 5e-3,
    displacement_to_size: 0.1,
    volume_above_strength: 0.01,
};

const NONLINEAR_LIMITS: NonlinearLimits = NonlinearLimits {
    force_balance_relative: 1e-2,
    bend_within_element: 0.05,
    elastic_strain: 0.05,
    small_theory_displacement_to_size: 0.1,
    small_theory_plastic_strain: 0.05,
};

const DEFAULT_INCREMENTS: Increments = Increments {
    first: 0.1,
    smallest: 1e-5,
    largest: 0.2,
    limit: 500,
};

const USER_UMAT_SCRIPT: &str = r#"
version=$(ccx -v 2>&1) || true
grep -Fxq 'This is Version 2.23' <<< "$version" || exit 78
cp /input/beam.inp .
if [ -f /input/umat_user.c ]; then
    gcc -O2 -shared -fPIC /input/umat_user.c -o libABAQUS_ISOGAZE.so -lm
elif [ -f /input/umat_user.f ]; then
    gfortran -O2 -shared -fPIC /input/umat_user.f -o libABAQUS_ISOGAZE.so
elif [ -f /input/umat_user.mfront ]; then
    command -v mfront >/dev/null 2>&1 || { echo "*ERROR: mfront not installed in container"; exit 79; }
    mfront --obuild --interface=calculix /input/umat_user.mfront
fi
export LD_LIBRARY_PATH=".:${LD_LIBRARY_PATH:-}"
TIMEFORMAT="isogaze_compute_seconds %R"
time ccx -i beam
"#;

#[derive(Debug)]
pub(crate) struct MaterialLaws {
    model: SolidModel,
}

impl MaterialLaws {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        for step in case.steps() {
            model.require_held_bodies(step)?;
        }
        model.require_places()?;
        for body in &model.bodies {
            if body.material.user_law.is_some() {
                return Err(CaseError::UnsupportedAnalysis(
                    "The CalculiX image lacks external material support. Select an engine with a user material interface.".into(),
                ).into());
            }
            if body.material.rate_dependent.is_some() {
                return Err(CaseError::UnsupportedAnalysis(
                    "The CalculiX connector requires a user material for Cowper-Symonds rate dependence.".into(),
                ).into());
            }
        }
        if model
            .bodies
            .iter()
            .any(|body| body.material.viscoelastic.is_some())
        {
            return Err(CaseError::UnsupportedAnalysis(
                "Prony relaxation requires a viscoelastic solver. Norton creep cannot reproduce the equilibrium modulus.".into(),
            ).into());
        }
        let connector = Self { model };
        connector.require_suitable_elements()?;
        Ok(connector)
    }

    fn require_suitable_elements(&self) -> Result<(), CaseError> {
        for body in &self.model.bodies {
            if let Some(law) = &body.material.hyperelastic {
                let shear = law.initial_shear_modulus_pa();
                if law
                    .initial_bulk_modulus_pa()
                    .is_none_or(|bulk| bulk > 1000. * shear)
                {
                    return Err(CaseError::UnsupportedAnalysis(
                        "The displacement formulation is limited to a finite bulk to shear modulus ratio up to 1000. Use a mixed pressure formulation for higher ratios.".into(),
                    ));
                }
            }
        }
        let nearly_incompressible = self.model.bodies.iter().any(|b| {
            b.material
                .hyperelastic
                .as_ref()
                .is_some_and(|h| h.is_nearly_incompressible())
        });
        if nearly_incompressible
            && matches!(self.model.mesh.elements, Elements::QuadraticTetrahedra(_))
        {
            return Err(CaseError::UnsupportedAnalysis(
                "nearly incompressible hyperelastic material on C3D10 tetrahedra. Volumetric locking corrupts pressure and stiffness; use reduced-integration hexahedra (hexahedron20). Nearly incompressible tetrahedra".into(),
            ));
        }
        Ok(())
    }

    fn is_linear_ortho_thermal(&self) -> bool {
        self.model.case.capability() == Capability::OrthotropicThermalElasticity
    }

    fn stress_unit_pa(&self) -> f64 {
        if self.model.bodies.iter().all(|body| {
            body.material.elastic.is_some()
                && body.material.plastic.is_none()
                && body.material.creep.is_some()
        }) {
            1e6
        } else {
            1.
        }
    }

    fn is_large(&self) -> bool {
        self.model.case.steps().iter().any(|step| {
            matches!(
                step.analysis,
                Analysis::Static {
                    displacement: DisplacementTheory::Large,
                    ..
                } | Analysis::Visco {
                    displacement: DisplacementTheory::Large,
                    ..
                }
            )
        })
    }

    fn body_nodes(&self, body_index: usize) -> Vec<usize> {
        let cells: Vec<_> = self.model.mesh.elements.iter().collect();
        let mut nodes: Vec<usize> = self.model.bodies[body_index]
            .elements
            .iter()
            .flat_map(|&el| cells[el].iter().copied())
            .collect();
        nodes.sort_unstable();
        nodes.dedup();
        nodes
    }

    fn uniform_temperatures(&self, step: &Step) -> BTreeMap<usize, f64> {
        let mut temps = BTreeMap::new();
        for condition in &step.conditions {
            if let (Target::Body(name), ConditionKind::UniformTemperature { temperature_k }) =
                (&condition.target, condition.kind)
                && let Some(index) = self
                    .model
                    .case
                    .bodies()
                    .iter()
                    .position(|b| b.name == *name)
            {
                for node in self.body_nodes(index) {
                    temps.insert(node, temperature_k);
                }
            }
        }
        temps
    }

    fn write_step_header(&self, deck: &mut String, step: &Step) {
        let nlgeom = if self.is_large() { ",NLGEOM" } else { "" };
        match step.analysis {
            Analysis::Static { increments, .. } => {
                if self.is_linear_ortho_thermal() {
                    writeln!(deck, "*STEP\n*STATIC{}", deck::equation_solver(&self.model)).unwrap();
                } else {
                    let inc = increments.unwrap_or(DEFAULT_INCREMENTS);
                    writeln!(
                        deck,
                        "*STEP{nlgeom},INC={}\n*STATIC{}\n{:.10e},1.,{:.10e},{:.10e}",
                        inc.limit,
                        deck::equation_solver(&self.model),
                        inc.first,
                        inc.smallest,
                        inc.largest,
                    )
                    .unwrap();
                }
            }
            Analysis::Visco {
                duration_s,
                increments,
                ..
            } => {
                let inc = increments.unwrap_or(Increments {
                    first: 1e-5,
                    smallest: 1e-8,
                    largest: 0.01,
                    limit: 1000,
                });
                let has_creep = self
                    .model
                    .bodies
                    .iter()
                    .any(|b| b.material.creep.is_some() || b.material.viscoelastic.is_some());
                let cetol = if has_creep { ",CETOL=1e-3" } else { "" };
                writeln!(
                    deck,
                    "*STEP{nlgeom},INC={}\n*VISCO{cetol}{}\n{:.10e},{:.10e},{:.10e},{:.10e}",
                    inc.limit,
                    deck::equation_solver(&self.model),
                    inc.first * duration_s,
                    duration_s,
                    inc.smallest * duration_s,
                    inc.largest * duration_s,
                )
                .unwrap();
            }
            _ => unreachable!("MaterialLaws handles only static and visco steps"),
        }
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

fn read_strain(block: &str, points: usize) -> Result<Vec<[f64; 6]>, SolveError> {
    Ok(calculix::read_field(block, "TOSTRAIN", 6, points)?
        .chunks_exact(6)
        .map(|row| std::array::from_fn(|component| row[component]))
        .collect())
}

impl Connector for MaterialLaws {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let model = &self.model;
        let umat_name_owned = model
            .bodies
            .iter()
            .find_map(|b| b.material.user_law.as_ref())
            .map(|u| {
                let raw = u.name.as_str();
                if let Some(builtin) = raw.strip_prefix("calculix_") {
                    builtin.to_ascii_uppercase()
                } else {
                    format!("@ABAQUS_{}", raw.to_ascii_uppercase())
                }
            });
        let mut text = write_model_with_materials(
            model,
            false,
            umat_name_owned.as_deref(),
            self.stress_unit_pa(),
        );

        let first_temps = self.uniform_temperatures(&model.case.steps()[0]);
        if !first_temps.is_empty() {
            text.push_str("*INITIAL CONDITIONS,TYPE=TEMPERATURE\n");
            for (&node, &temp) in &first_temps {
                writeln!(text, "{},{temp:.10e}", node + 1).unwrap();
            }
        }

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

        let needs_pe = matches!(
            model.case.capability(),
            Capability::CreepAndRateDependence | Capability::UserMaterialLaws
        );
        let el_fields = if needs_pe { "S,E,PEEQ" } else { "S,E" };

        for (index, step) in model.case.steps().iter().enumerate() {
            self.write_step_header(&mut text, step);
            if index > 0 {
                text.push_str("*BOUNDARY,OP=NEW\n*CLOAD,OP=NEW\n*DLOAD,OP=NEW\n");
            }
            deck::fixed(&mut text, &model.supports(step));
            deck::displacements(&mut text, model, step);
            deck::scaled_loads(&mut text, model, step, self.stress_unit_pa());
            let temps = self.uniform_temperatures(step);
            if !temps.is_empty() {
                text.push_str("*TEMPERATURE\n");
                for (&node, &temp) in &temps {
                    writeln!(text, "{},{temp:.10e}", node + 1).unwrap();
                }
            }
            if self.is_linear_ortho_thermal() {
                writeln!(text, "*NODE FILE\nU,RF\n*EL FILE\n{el_fields}\n*END STEP").unwrap();
            } else {
                writeln!(
                    text,
                    "*NODE FILE,FREQUENCY=100000\nU,RF\n*EL FILE,FREQUENCY=100000\n{el_fields}\n*END STEP"
                )
                .unwrap();
            }
        }

        if let Some(body) = model.bodies.iter().find(|b| b.material.user_law.is_some())
            && let Some(user) = &body.material.user_law
        {
            match &user.source {
                UserLawSource::CalculixUmat { code } => {
                    let file = if code.contains("subroutine") || code.contains("SUBROUTINE") {
                        "umat_user.f"
                    } else {
                        "umat_user.c"
                    };
                    fs::write(directory.join(file), code)?;
                }
                UserLawSource::Mfront { code } => {
                    fs::write(directory.join("umat_user.mfront"), code)?;
                }
            }
            deck::save(&text, directory)?;
            return Ok(USER_UMAT_SCRIPT);
        }

        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                movements: 1,
                values_per_point: 13,
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "material law analysis")?;
        let model = &self.model;
        let points = model.mesh.points.len();
        let blocks = modes::Blocks::read(work)?;
        let increments = fs::read_to_string(work.join("beam.sta"))
            .map(|s| increments_of(&s))
            .unwrap_or_default();

        let mut step_states = Vec::new();
        for (index, step) in model.case.steps().iter().enumerate() {
            let displacement = results::vectors(blocks.nth("DISP", index)?, "DISP", points)?;
            let mut internal = results::vectors(blocks.nth("FORC", index)?, "FORC", points)?;
            let mut stress = results::tensors(blocks.nth("STRESS", index)?, points)?;
            let unit = self.stress_unit_pa();
            if unit != 1. {
                for component in internal
                    .iter_mut()
                    .flatten()
                    .chain(stress.iter_mut().flatten())
                {
                    *component *= unit;
                }
            }
            let strain = blocks
                .nth("TOSTRAIN", index)
                .ok()
                .and_then(|b| read_strain(b, points).ok());
            let inelastic = blocks
                .nth("PE", index)
                .ok()
                .and_then(|b| calculix::read_field(b, "PE", 1, points).ok());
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
            let force_scale_n = model.largest_region_force(step, |node| {
                reaction.get(&node).copied().unwrap_or_default()
            });
            let count = increments.get(&(index as u32 + 1)).copied().unwrap_or(1);
            let evidence = StepEvidence {
                step: step.name.to_string(),
                increments: count,
                applied_force_n: total(&applied),
                reaction_force_n: total(&reaction),
                force_scale_n,
                moment_balance: model.moment_balance(&shape, &applied, &reaction, force_scale_n),
                maximum_displacement_m: displacement.iter().map(|&u| norm(u)).fold(0., f64::max),
                bend_within_element: 0.,
                maximum_von_mises_stress_pa: model
                    .largest_in_bodies(|node| results::von_mises(stress[node])),
                maximum_plastic_strain: inelastic
                    .as_ref()
                    .map(|pe| model.largest_in_bodies(|node| pe[node])),
                assembly: None,
            };
            step_states.push((
                evidence,
                displacement,
                stress,
                strain,
                inelastic,
                reaction,
                applied,
            ));
        }

        let outputs = model.outputs(|output| {
            let step = model.case.step_of(output);
            let (_, disp, stress, strain, inelastic, reaction, _) = model
                .case
                .steps()
                .iter()
                .zip(&step_states)
                .find(|(other, _)| other.name == step.name)
                .map(|(_, state)| state)
                .expect("each step has a state");
            match &output.quantity {
                Quantity::Displacement { place, component } => {
                    model.at(place, |node| vector_component(*component, disp[node]))
                }
                Quantity::Stress { place, component } => {
                    model.at(place, |node| stress_component(*component, stress[node]))
                }
                Quantity::Strain { place, component } => model.at(place, |node| {
                    strain
                        .as_ref()
                        .map_or(f64::NAN, |s| strain_component(*component, s[node]))
                }),
                Quantity::PlasticStrain { place } | Quantity::CreepStrain { place } => model
                    .at(place, |node| {
                        inelastic.as_ref().map_or(f64::NAN, |pe| pe[node])
                    }),
                Quantity::ReactionForce { region, component } => {
                    let total = model
                        .mesh
                        .surface(region)?
                        .measure
                        .nodes
                        .iter()
                        .filter_map(|node| reaction.get(node))
                        .fold([0.; 3], |sum, &force| add(sum, force));
                    Ok(vector_component(*component, total))
                }
                other => unreachable!("unsupported output {other:?} in material law analysis"),
            }
        })?;

        let last = step_states.last().expect("at least one step");
        let mut fields = vec![
            results::point_field("displacement_m", &last.1),
            results::point_field("stress_pa", &last.2),
        ];
        if let Some(strain) = &last.3 {
            fields.push(results::point_field("strain", strain));
        }
        if let Some(inelastic) = &last.4 {
            let pe: Vec<[f64; 1]> = inelastic.iter().map(|&v| [v]).collect();
            fields.push(results::point_field("inelastic_strain", &pe));
        }

        let details = if self.is_linear_ortho_thermal() {
            let first = &step_states[0];
            AnalysisEvidence::Static(StaticEvidence {
                node_residual_n: None,
                stress_peak: None,
                applied_force_n: first.0.applied_force_n,
                reaction_force_n: first.0.reaction_force_n,
                force_scale_n: first.0.force_scale_n,
                moment_balance: first.0.moment_balance,
                maximum_displacement_m: first.0.maximum_displacement_m,
                maximum_von_mises_stress_pa: first
                    .0
                    .maximum_von_mises_stress_pa
                    .values()
                    .copied()
                    .fold(0., f64::max),
                volume_above_strength: None,
            })
        } else {
            AnalysisEvidence::Nonlinear(NonlinearEvidence {
                deformed_mesh: calculix::mesh_quality(
                    &self.deformed(&last.1),
                    &model.mesh.elements,
                ),
                steps: step_states.into_iter().map(|s| s.0).collect(),
            })
        };

        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details,
            },
            sources: ResultSources::calculix(work)?,
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let model = &self.model;
        let finished = results::finished(&solution.log);
        let mut checks = vec![
            solver_finished(finished, "CalculiX did not finish the material law solve.")?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
        ];

        match model.case.capability() {
            Capability::OrthotropicThermalElasticity => {
                let AnalysisEvidence::Static(found) = &evidence.details else {
                    return Err(results::foreign_evidence());
                };
                checks.push(force_balance(
                    found.applied_force_n,
                    found.reaction_force_n,
                    found.force_scale_n,
                    &STATIC_LIMITS,
                )?);
                checks.push(moment_balance(
                    "statics.moment-balance",
                    &[found.moment_balance],
                )?);
                checks.push(small_displacement(
                    found.maximum_displacement_m,
                    model.extent_m(),
                    &STATIC_LIMITS,
                )?);

                let mut positive_definite = true;
                let mut temp_in_table = true;
                let mut obs_temp = None;
                let mut table_range = None;
                for (idx, body) in model.bodies.iter().enumerate() {
                    if let Some(ortho) = body.material.orthotropic
                        && !ortho.is_positive_definite()
                    {
                        positive_definite = false;
                    }
                    if let Some(aniso) = body.material.anisotropic
                        && !aniso.is_positive_definite()
                    {
                        positive_definite = false;
                    }
                    if let Some(table) = &body.material.elastic_temperature {
                        let lo = table.first().map(|p| p.temperature_k).unwrap_or(0.);
                        let hi = table.last().map(|p| p.temperature_k).unwrap_or(0.);
                        table_range = Some([lo, hi]);
                        let body_name = &model.case.bodies()[idx].name;
                        for step in model.case.steps() {
                            for cond in &step.conditions {
                                if let (
                                    Target::Body(name),
                                    ConditionKind::UniformTemperature { temperature_k },
                                ) = (&cond.target, cond.kind)
                                    && name == body_name
                                {
                                    obs_temp = Some(temperature_k);
                                    if temperature_k < lo || temperature_k > hi {
                                        temp_in_table = false;
                                    }
                                }
                            }
                        }
                    }
                }
                checks.push(elastic_stability(
                    positive_definite,
                    temp_in_table,
                    obs_temp,
                    table_range,
                )?);
            }
            Capability::CreepAndRateDependence
            | Capability::RubberFoamViscoelastic
            | Capability::UserMaterialLaws => {
                let AnalysisEvidence::Nonlinear(found) = &evidence.details else {
                    return Err(results::foreign_evidence());
                };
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
                checks.push(step_force_balance(&balances, &NONLINEAR_LIMITS)?);
                checks.push(moment_balance("nonlinear.moment-balance", &moments)?);
                checks.push(element_distortion(
                    found.deformed_mesh,
                    &model.mesh_limits(),
                )?);

                match model.case.capability() {
                    Capability::CreepAndRateDependence => {
                        let total_inc: u32 = found.steps.iter().map(|s| s.increments).sum();
                        let max_inelastic = found
                            .steps
                            .iter()
                            .filter_map(|s| s.maximum_plastic_strain.as_ref())
                            .flat_map(BTreeMap::values)
                            .copied()
                            .fold(0., f64::max);
                        checks.push(creep_time_resolution(total_inc, max_inelastic, 2)?);
                    }
                    Capability::RubberFoamViscoelastic => {
                        let mut stable = true;
                        let mut detail = String::new();
                        for body in &model.bodies {
                            if let Some(hyper) = &body.material.hyperelastic {
                                let (ok, msg) =
                                    check_hyperelastic_drucker_stability(hyper, [0.5, 2.5]);
                                if !ok {
                                    stable = false;
                                    detail = msg;
                                }
                            }
                        }
                        let elem_ok = self.require_suitable_elements().is_ok();
                        checks.push(hyperelastic_stability(stable, elem_ok, &detail)?);
                    }
                    Capability::UserMaterialLaws => {
                        let source_bytes: usize = model
                            .bodies
                            .iter()
                            .filter_map(|b| b.material.user_law.as_ref())
                            .map(|u| match &u.source {
                                UserLawSource::CalculixUmat { code }
                                | UserLawSource::Mfront { code } => code.len(),
                            })
                            .sum();
                        checks.push(user_material_sandbox(finished, source_bytes)?);
                    }
                    _ => {}
                }
            }
            _ => {}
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
        if self.is_linear_ortho_thermal() {
            serde_json::json!(STATIC_LIMITS)
        } else {
            serde_json::json!(NONLINEAR_LIMITS)
        }
    }

    fn limitations(&self) -> Vec<String> {
        vec!["Material law verification checks equilibrium, mesh quality, stiffness stability and time integration within the tested strain and temperature ranges.".into()]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        self.model.mesh_quality()
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.model.mesh_failures()
    }
}
