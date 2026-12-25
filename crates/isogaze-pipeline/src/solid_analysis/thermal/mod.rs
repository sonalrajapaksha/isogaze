mod balance;
mod deck;
mod elmer;
pub mod map;

use super::{
    SolidModel,
    outputs::{stress_component, vector_component},
    results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::solid_analysis::result_size::StoredFields;
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver,
    connector::{Connector, ConnectorResult},
    general::{Analysis, Place, Quantity, Target},
    general_evidence::{AnalysisEvidence, GeneralEvidence},
    geometry::{Vector, add, norm, subtract},
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use balance::BodyIntegrals;
use isogaze_core::{
    Field,
    formats::{FrdFrame, read_frd_frames},
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_element_mesh, solver_finished,
        thermal::{
            self, RADIATION_SCREEN_K, STEADY_BALANCE_TOLERANCE, TRANSIENT_BALANCE_TOLERANCE,
            ThermalEvidence,
        },
    },
};
use std::path::Path;

#[derive(Debug)]
pub(crate) struct Thermal {
    model: SolidModel,
}

impl Thermal {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        model.require_places()?;
        if let Some(step) = case.steps().last()
            && matches!(step.analysis, Analysis::Static { .. })
        {
            model.require_held_bodies(step)?;
            let held = model.held_axes(step);
            for output in case.outputs() {
                if let Quantity::Stress {
                    place: Place::Point { point_m },
                    ..
                } = output.quantity
                    && held.contains_key(&model.node_at(point_m)?)
                {
                    return Err(SolveError::InvalidCase(format!(
                        "stress output {} lies on a support. Use an interior mesh point or an area mean",
                        output.name
                    )));
                }
            }
        }
        Ok(Self { model })
    }
}

impl Connector for Thermal {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        deck::write(&self.model, directory)
    }

    fn require_storable_result(&self, solver: Solver, limit: u64) -> Result<(), SolveError> {
        let has_stress = matches!(
            self.model.case.steps().last().map(|step| &step.analysis),
            Some(Analysis::Static { .. })
        );
        let values_per_point = match (has_stress, solver) {
            (true, _) => 10,
            (false, Solver::Elmer) => 1,
            (false, _) => 4,
        };
        self.model.require_storable_result(
            StoredFields {
                movements: u32::from(has_stress),
                values_per_point,
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "thermal step")?;
        let model = &self.model;
        let coupled = model.case.steps().len() == 2;
        let thermal_file = if coupled { "heat.frd" } else { "beam.frd" };
        let frames = read_frd_frames(&work.join(thermal_file), generation)
            .map_err(|error| SolveError::Failed(error.to_string()))?;
        let sources = ResultSources::calculix_thermal(work, coupled)?;
        self.read_frames(work, generation, frames, sources)
    }

    fn write_elmer(&self, directory: &Path) -> Result<&'static str, SolveError> {
        elmer::write(&self.model, directory)
    }

    fn read_elmer(
        &self,
        work: &Path,
        log: &str,
        generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        let (file, frame) = elmer::read(&self.model, work, log, generation)?;
        let sources = ResultSources::single(isogaze_core::project::sha256_file(&file)?);
        self.read_frames(work, generation, vec![frame], sources)
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Thermal(found) = &evidence.details else {
            return Err(SolveError::Failed("thermal evidence is missing".into()));
        };
        let mut checks = vec![
            solver_finished(
                if solution.provenance.solver == crate::Solver::Elmer {
                    elmer::finished(&solution.log)
                } else {
                    results::finished(&solution.log)
                },
                "The solver did not complete the thermal analysis.",
            )?,
            finite_element_mesh(self.model.quality(), &self.model.mesh_limits())?,
            expected_values(&self.model.case.expected_values(&evidence.outputs))?,
        ];
        checks.extend(thermal::checks(found)?);
        Ok(checks)
    }

    fn conditions(&self) -> Conditions {
        conditions::known(&self.model)
    }

    fn reached(&self, evidence: &GeneralEvidence) -> Parameters {
        conditions::reached(&self.model, evidence)
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!({
            "steady_balance_relative": STEADY_BALANCE_TOLERANCE,
            "transient_balance_relative": TRANSIENT_BALANCE_TOLERANCE,
            "radiation_screen_k": RADIATION_SCREEN_K,
        })
    }

    fn limitations(&self) -> Vec<String> {
        vec![
            "Conduction uses constant, isotropic solid material properties and perfectly bonded conforming interfaces.".into(),
            "This thermal model omits radiation and phase change.".into(),
            "The error at a mesh point and at a saved time depends on the spatial and temporal discretisation. Check those independently.".into(),
        ]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        self.model.mesh_quality()
    }
    fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.model.mesh_failures()
    }
}

fn frame_field<'a>(frame: &'a FrdFrame, names: &[&str]) -> Result<&'a Field, SolveError> {
    frame
        .dataset
        .fields
        .iter()
        .find(|field| names.contains(&field.name.as_str()))
        .ok_or_else(|| {
            SolveError::Failed(format!(
                "CalculiX frame {} is missing {}",
                frame.increment, names[0]
            ))
        })
}

impl Thermal {
    fn read_frames(
        &self,
        work: &Path,
        generation: u64,
        frames: Vec<FrdFrame>,
        sources: ResultSources,
    ) -> Result<ConnectorResult, SolveError> {
        let model = &self.model;
        let final_frame = frames
            .last()
            .ok_or_else(|| SolveError::Failed("CalculiX returned no thermal frame".into()))?;
        let temperature = frame_field(final_frame, &["NDTEMP", "TEMP"])?;
        let temperature_at = |node| temperature.values.value_f64(node).unwrap_or(f64::NAN);
        let body_bounds: Vec<_> = model
            .bodies
            .iter()
            .enumerate()
            .filter_map(|(index, body)| {
                Some((
                    deck::body_nodes(model, index),
                    body.material.origin.as_ref()?.valid?.temperature_k?,
                ))
            })
            .collect();
        let mut inside_material_temperature_range = true;
        let mut minimum_k = f64::INFINITY;
        let mut maximum_k = f64::NEG_INFINITY;
        for frame in &frames {
            let values = &frame_field(frame, &["NDTEMP", "TEMP"])?.values;
            for node in 0..values.len() {
                let value = values.value_f64(node).unwrap();
                minimum_k = minimum_k.min(value);
                maximum_k = maximum_k.max(value);
            }
            inside_material_temperature_range &= body_bounds.iter().all(|(nodes, bounds)| {
                nodes.iter().all(|&node| {
                    values
                        .value_f64(node)
                        .is_some_and(|value| value >= bounds[0] && value <= bounds[1])
                })
            });
        }
        let step = &model.case.steps()[0];
        let duration_s = match step.analysis {
            Analysis::TransientHeat { duration_s, .. } => Some(duration_s),
            _ => None,
        };
        let transient = duration_s.is_some();
        let includes_heat = !matches!(step.analysis, Analysis::Static { .. });
        let integrals = includes_heat.then(|| BodyIntegrals::new(model));
        let balances = if let Some(integrals) = &integrals
            && (!transient || frames.len() > 1)
        {
            let samples = if transient {
                frames.as_slice()
            } else {
                std::slice::from_ref(final_frame)
            };
            Some(integrals.measure(model, step, samples, transient)?)
        } else {
            None
        };

        let (state, mechanical) = if let Some(last) = model.case.steps().last()
            && matches!(last.analysis, Analysis::Static { .. })
        {
            let points = model.mesh.points.len();
            let frd = results::frd(work)?;
            let displacement = results::vectors(&frd, "DISP", points)?;
            let stress = results::tensors(&frd, points)?;
            let forces = results::vectors(&frd, "FORC", points)?;
            let applied = model.applied_loads(last);
            let held = model.held_axes(last);
            let support = |node: usize| -> Vector {
                let load = applied.get(&node).copied().unwrap_or_default();
                let axes = held.get(&node).copied().unwrap_or_default();
                std::array::from_fn(|i| {
                    if axes[i] {
                        forces[node][i] - load[i]
                    } else {
                        0.
                    }
                })
            };
            let reaction = held
                .keys()
                .fold([0.; 3], |sum, &node| add(sum, support(node)));
            let force_net = norm(add(
                reaction,
                applied.values().fold([0.; 3], |sum, &load| add(sum, load)),
            ));
            let force_scale = held
                .keys()
                .map(|&node| norm(support(node)))
                .sum::<f64>()
                .max(applied.values().map(|&load| norm(load)).sum::<f64>());
            (
                Some((displacement, stress, forces, applied, held)),
                Some((force_net, force_scale)),
            )
        } else {
            (None, None)
        };
        let outputs = model.outputs(|output| match &output.quantity {
            Quantity::Temperature { place, time_s } => {
                let frame = observed_frame(&frames, final_frame, *time_s)?;
                let field = frame_field(frame, &["NDTEMP", "TEMP"])
                    .map_err(|error| CaseError::UnsupportedAnalysis(error.to_string()))?;
                model.at(place, |node| field.values.value_f64(node).unwrap_or(f64::NAN))
            }
            Quantity::HeatFlow { region, time_s, .. } => {
                let condition = step.conditions.iter().find(|condition| {
                    matches!(&condition.target, Target::Region(name) if name == region)
                }).ok_or_else(|| CaseError::UnsupportedAnalysis(format!("heat flow needs a thermal condition on {region}")))?;
                let frame = observed_frame(&frames, final_frame, *time_s)?;
                let power = integrals.as_ref().expect("heat-flow output needs a conduction solution")
                    .boundary_power(model, step, condition, frame, &frames)
                    .map_err(|error| CaseError::UnsupportedAnalysis(error.to_string()))?;
                Ok(output.quantity.heat_flow_value(power, model.mesh.surface(region)?.measure.area))
            }
            Quantity::Displacement { place, component } => {
                let (displacement, ..) = state.as_ref().unwrap();
                model.at(place, |node| vector_component(*component, displacement[node]))
            }
            Quantity::Stress { place, component } => {
                let (_, stress, ..) = state.as_ref().unwrap();
                model.at(place, |node| stress_component(*component, stress[node]))
            }
            Quantity::ReactionForce { region, component } => {
                let (_, _, forces, applied, held) = state.as_ref().unwrap();
                let nodes = &model.mesh.surface(region)?.measure.nodes;
                let reaction = nodes.iter().fold([0.;3], |sum, &node| {
                    let load = applied.get(&node).copied().unwrap_or_default();
                    let axes = held.get(&node).copied().unwrap_or_default();
                    let net = subtract(forces[node], load);
                    add(sum, std::array::from_fn(|axis| if axes[axis] { net[axis] } else { 0. }))
                });
                Ok(vector_component(*component, reaction))
            }
            _ => Err(CaseError::UnsupportedAnalysis(format!("the thermal output {}", output.name))),
        })?;
        let values: Vec<_> = (0..temperature.values.len())
            .map(|node| [temperature_at(node)])
            .collect();
        let mut fields = vec![results::point_field("temperature_k", &values)];
        if let Some((displacement, stress, forces, ..)) = state {
            fields.extend([
                results::point_field("displacement_m", &displacement),
                results::point_field("stress_pa", &stress),
                results::point_field("nodal_force_n", &forces),
            ]);
        } else if let Ok(flux) = frame_field(final_frame, &["FLUX", "HFL"]) {
            let mut flux = flux.clone();
            flux.name = "heat_flux_w_m2".into();
            fields.push(flux);
        }
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::Thermal(ThermalEvidence {
                    minimum_k,
                    maximum_k,
                    thermal_balance: balances,
                    mechanical_balance_n: mechanical,
                    transient,
                    requested_time_s: duration_s,
                    final_time_s: final_frame.time,
                    balance_start_time_s: transient.then(|| frames[0].time),
                    has_material_temperature_range: !body_bounds.is_empty(),
                    inside_material_temperature_range,
                    stress_free_temperatures_k: model
                        .bodies
                        .iter()
                        .filter_map(|b| b.material.expansion.map(|e| e.stress_free_temperature_k))
                        .collect(),
                }),
            },
            sources,
        })
    }
}

fn observed_frame<'a>(
    frames: &'a [FrdFrame],
    last: &'a FrdFrame,
    time_s: Option<f64>,
) -> Result<&'a FrdFrame, CaseError> {
    match time_s {
        None => Ok(last),
        Some(time) => frames
            .iter()
            .find(|frame| (frame.time - time).abs() <= 1e-5 * time.max(1.))
            .ok_or_else(|| {
                CaseError::UnsupportedAnalysis(format!(
                    "thermal output at {time} s requires a saved frame"
                ))
            }),
    }
}
