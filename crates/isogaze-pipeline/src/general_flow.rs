use crate::{
    CaseError, FlowCase, FlowCondition, GeneralCase, InletProfile, MeshQuality, Patch, Progress,
    Solution, SolveError,
    connector::{Connector, ConnectorResult},
    flow::{
        FlowMesh, FlowNumerics, FlowPatch, FlowSetup, InletPressure, InletVelocity, Opening,
        PatchRole,
    },
    general::Quantity,
    general_evidence::{AnalysisEvidence, GeneralEvidence, OutputValue},
    geometry::{Vector, cross, dot, norm, polygon_area_and_centre, scale, subtract, unit},
    mesh_budget::MeshBudget,
    openfoam,
    polymesh::PolyMesh,
    verification::{FLOW_MESH_LIMITS, ResultSources},
};
use isogaze_core::Association;
use isogaze_verify::{
    MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_volume_mesh,
        flow::{MASS_IMBALANCE_LIMIT, RESIDUAL_LIMIT, convergence, mass_balance},
        solver_finished,
    },
};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug)]
pub(crate) struct GeneralFlow {
    case: GeneralCase,
    setup: FlowSetup,
    declared_inflow: f64,
    wall_flow_scale: f64,
    depth_axis: Option<usize>,
}

impl GeneralFlow {
    pub(crate) fn new(
        case: &GeneralCase,
        input: FlowCase,
        source: PolyMesh,
        budget: &mut MeshBudget,
    ) -> Result<Self, SolveError> {
        for output in case.outputs() {
            let names = match &output.quantity {
                Quantity::VolumeFlow { region } => [Some(region), None],
                Quantity::PressureDrop { from, to } => [Some(from), Some(to)],
                quantity => {
                    return Err(CaseError::UnsupportedAnalysis(format!(
                        "the output {} in general laminar flow",
                        quantity.unit()
                    ))
                    .into());
                }
            };
            for region in names.into_iter().flatten() {
                if source.patch(region).is_none() {
                    return Err(CaseError::UnknownRegion {
                        region: region.to_string(),
                    }
                    .into());
                }
            }
        }
        let openings = |wanted: fn(&FlowCondition) -> bool| {
            input
                .boundaries
                .iter()
                .filter(|boundary| wanted(&boundary.condition))
                .count()
        };
        if openings(|condition| matches!(condition, FlowCondition::VelocityInlet { .. })) == 1
            && openings(|condition| matches!(condition, FlowCondition::PressureOutlet { .. })) == 1
            && openings(|condition| {
                matches!(
                    condition,
                    FlowCondition::MovingWall { .. }
                        | FlowCondition::RotatingWall { .. }
                        | FlowCondition::SlipWall
                )
            }) == 0
        {
            let setup = FlowSetup::external(&input, source, budget)?;
            let declared_inflow = crate::verification::declared_volume_flow(&setup);
            setup.require_storable_result()?;
            return Ok(Self {
                case: case.clone(),
                setup,
                declared_inflow,
                wall_flow_scale: 0.,
                depth_axis: None,
            });
        }
        let on_median_dual = source.is_tetrahedral();
        let mesh = if on_median_dual {
            source.median_dual(budget)?
        } else {
            source
        };
        let mut declared_inflow = 0.;
        let mut wall_flow_scale = 0.;
        let mut patches = Vec::with_capacity(input.boundaries.len());
        for boundary in input.boundaries {
            let role = match boundary.condition {
                FlowCondition::VelocityInlet {
                    mean_velocity_m_s,
                    profile,
                } => {
                    let patch =
                        mesh.patch(&boundary.region)
                            .ok_or_else(|| CaseError::UnknownRegion {
                                region: boundary.region.to_string(),
                            })?;
                    let vectors = patch
                        .faces
                        .clone()
                        .map(|face| polygon_area_and_centre(&mesh.face_points(face)).0)
                        .collect::<Vec<_>>();
                    let area: f64 = vectors.iter().copied().map(norm).sum();
                    let reynolds = 2. * (area / std::f64::consts::PI).sqrt() * mean_velocity_m_s
                        / input.fluid.kinematic_viscosity_m2_s;
                    if !reynolds.is_finite() || reynolds >= 2000. {
                        return Err(CaseError::OutOfRange {
                            field: format!("Reynolds number at {}", boundary.region),
                            value: reynolds,
                            range: "below 2000".into(),
                        }
                        .into());
                    }
                    let velocities = match profile {
                        InletProfile::Uniform => vectors
                            .iter()
                            .map(|area| {
                                unit(*area)
                                    .map(|normal| scale(normal, -mean_velocity_m_s))
                                    .ok_or_else(|| CaseError::UnsuitableRegion {
                                        region: boundary.region.to_string(),
                                        detail: "an inlet face has no area".into(),
                                    })
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                        InletProfile::FullyDeveloped => Opening::measure(&mesh, &boundary.region)?
                            .developed_profile(&boundary.region, mean_velocity_m_s, budget)?,
                    };
                    declared_inflow += -velocities
                        .iter()
                        .zip(vectors)
                        .map(|(&velocity, area)| dot(velocity, area))
                        .sum::<f64>();
                    PatchRole::Inlet {
                        velocity: InletVelocity::PerFace(velocities),
                        pressure: InletPressure::CopiedFromCell,
                    }
                }
                FlowCondition::PressureOutlet { gauge_pressure_pa } => PatchRole::Outlet {
                    kinematic_pressure: gauge_pressure_pa / input.fluid.density_kg_m3,
                },
                FlowCondition::NoSlipWall => PatchRole::Wall,
                FlowCondition::SlipWall => PatchRole::SlipWall,
                FlowCondition::MovingWall { velocity_m_s } => wall_role(
                    &mesh,
                    &boundary.region,
                    |_| velocity_m_s,
                    &mut wall_flow_scale,
                )?,
                FlowCondition::RotatingWall {
                    origin_m,
                    axis,
                    rad_s,
                } => {
                    let direction = unit(axis).ok_or_else(|| CaseError::UnsuitableRegion {
                        region: boundary.region.to_string(),
                        detail: "a rotating wall needs a nonzero axis".into(),
                    })?;
                    wall_role(
                        &mesh,
                        &boundary.region,
                        |centre| scale(cross(direction, subtract(centre, origin_m)), rad_s),
                        &mut wall_flow_scale,
                    )?
                }
            };
            patches.push(FlowPatch {
                name: boundary.region.to_string(),
                role,
            });
        }
        if declared_inflow == 0. && wall_flow_scale == 0. {
            return Err(CaseError::UnsupportedAnalysis(
                "a closed flow needs at least one moving face with nonzero speed".into(),
            )
            .into());
        }
        let depth_axis = mesh.one_layer_depth(
            |end| {
                patches.iter().any(|patch| {
                    patch.name == end.name.as_str() && matches!(patch.role, PatchRole::SlipWall)
                })
            },
            |axis| {
                patches.iter().all(|patch| match &patch.role {
                    PatchRole::Inlet { velocity, .. } | PatchRole::MovingWall(velocity) => {
                        match velocity {
                            InletVelocity::Uniform(velocity) => velocity[axis] == 0.,
                            InletVelocity::PerFace(velocities) => {
                                velocities.iter().all(|velocity| velocity[axis] == 0.)
                            }
                        }
                    }
                    _ => true,
                })
            },
        );
        let setup = FlowSetup {
            mesh: FlowMesh::External(mesh),
            on_median_dual,
            patches,
            density_kg_m3: input.fluid.density_kg_m3,
            kinematic_viscosity_m2_s: input.fluid.kinematic_viscosity_m2_s,
            initial_velocity: [0.; 3],
            numerics: FlowNumerics {
                iterations: input.solver.iterations,
                non_orthogonal_correctors: input.solver.non_orthogonal_correctors,
                pressure_relaxation: input.solver.pressure_relaxation,
                velocity_relaxation: input.solver.velocity_relaxation,
                gradient: "Gauss linear",
                interpolation: "linear",
                convection: "linearUpwind grad(U)",
                pressure_solver: "solver PCG; preconditioner DIC;",
            },
            expected_pressure_drop_pa: None,
            reference_section: None,
            maximum_speed_m_s: None,
        };
        setup.require_storable_result()?;
        Ok(Self {
            case: case.clone(),
            setup,
            declared_inflow,
            wall_flow_scale,
            depth_axis,
        })
    }

    fn quality(&self) -> isogaze_verify::CfdMeshQuality {
        let FlowMesh::External(mesh) = &self.setup.mesh else {
            unreachable!("general flow uses an exported mesh")
        };
        mesh.quality()
    }
}

fn wall_role(
    mesh: &PolyMesh,
    region: &crate::RegionName,
    speed: impl Fn(Vector) -> Vector,
    flow_scale: &mut f64,
) -> Result<PatchRole, CaseError> {
    let patch = mesh.patch(region).ok_or_else(|| CaseError::UnknownRegion {
        region: region.to_string(),
    })?;
    let velocities = patch
        .faces
        .clone()
        .map(|face| {
            let (area, centre) = polygon_area_and_centre(&mesh.face_points(face));
            let invalid = || CaseError::UnsuitableRegion {
                region: region.to_string(),
                detail: "wall motion must be tangent to each face and at most 100 m/s".into(),
            };
            let normal = unit(area).ok_or_else(invalid)?;
            let velocity = speed(centre);
            let magnitude = norm(velocity);
            let normal_speed = dot(velocity, normal);
            if !magnitude.is_finite() || magnitude > 100. || normal_speed.abs() > 1e-8 * magnitude {
                return Err(invalid());
            }
            *flow_scale += magnitude * norm(area);
            Ok(subtract(velocity, scale(normal, normal_speed)))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PatchRole::MovingWall(InletVelocity::PerFace(velocities)))
}

impl Connector for GeneralFlow {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        openfoam::write(&self.setup, directory)
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        let (dataset, patches, digest) = openfoam::read_flow(&self.setup, work, log, generation)?;
        let patch = |region: &crate::RegionName| -> Result<&Patch, SolveError> {
            patches
                .iter()
                .find(|patch| patch.name == region.as_str())
                .ok_or_else(|| {
                    SolveError::Failed(format!("OpenFOAM did not record patch {region}"))
                })
        };
        let outputs = self
            .case
            .outputs()
            .iter()
            .map(|output| {
                let value = match &output.quantity {
                    Quantity::VolumeFlow { region } => patch(region)?.outward_flow_m3_s,
                    Quantity::PressureDrop { from, to } => patch(from)?
                        .mean_pressure_pa
                        .zip(patch(to)?.mean_pressure_pa)
                        .map(|(entry, exit)| entry - exit),
                    _ => unreachable!("the connector validates output kinds"),
                }
                .ok_or_else(|| {
                    SolveError::Failed(format!("missing OpenFOAM output {}", output.name))
                })?;
                Ok((
                    output.name.to_string(),
                    OutputValue {
                        unit: output.quantity.unit().into(),
                        value,
                        relative_accuracy: output.relative_accuracy,
                    },
                ))
            })
            .collect::<Result<BTreeMap<_, _>, SolveError>>()?;
        Ok(ConnectorResult {
            dataset,
            evidence: GeneralEvidence {
                capability: self.case.capability(),
                outputs,
                details: AnalysisEvidence::Flow { patches },
            },
            sources: ResultSources::single(digest),
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Flow { patches } = &evidence.details else {
            return Err(SolveError::Failed("missing general flow evidence".into()));
        };
        let fluxes = patches
            .iter()
            .map(|patch| patch.outward_flow_m3_s)
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                SolveError::Failed("missing patch flux in the OpenFOAM result".into())
            })?;
        let closed = self.declared_inflow == 0.;
        let flow_scale = if closed {
            self.wall_flow_scale
        } else {
            self.declared_inflow
        };
        let imbalance = fluxes.iter().sum::<f64>().abs() / flow_scale;
        let mut wall_leak = 0_f64;
        let mut wrong_direction = false;
        let mut incoming = 0.;
        for (patch, flow) in patches.iter().zip(fluxes) {
            let Some(expected) = self
                .setup
                .patches
                .iter()
                .find(|expected| expected.name == patch.name)
            else {
                return Err(SolveError::Failed(format!(
                    "unexpected OpenFOAM patch {}",
                    patch.name
                )));
            };
            wrong_direction |= match expected.role {
                PatchRole::Inlet { .. } => {
                    incoming -= flow;
                    flow >= 0.
                }
                PatchRole::Outlet { .. } => flow <= 0.,
                PatchRole::Wall | PatchRole::SlipWall | PatchRole::Wedge => flow != 0.,
                PatchRole::MovingWall(_) => {
                    wall_leak = wall_leak.max(flow.abs() / flow_scale);
                    false
                }
            };
        }
        let inflow_error = if closed {
            wall_leak
        } else {
            (incoming / self.declared_inflow - 1.).abs().max(wall_leak)
        };
        let negligible = self
            .depth_axis
            .filter(|&axis| {
                let Some(velocity) = solution.dataset.field(Association::Cell, "U") else {
                    return false;
                };
                if velocity.components != 3 || velocity.values.is_empty() {
                    return false;
                }
                let mut peak = [0_f64; 3];
                for index in 0..velocity.values.len() {
                    let Some(value) = velocity.values.value_f64(index) else {
                        return false;
                    };
                    if !value.is_finite() {
                        return false;
                    }
                    peak[index % 3] = peak[index % 3].max(value.abs());
                }
                let speed = peak.into_iter().fold(0., f64::max);
                speed > 0. && peak[axis] <= speed * 64. * f64::EPSILON
            })
            .map(|axis| ["Ux", "Uy", "Uz"][axis]);
        let residuals = ["p", "Ux", "Uy", "Uz"].map(|equation| {
            solution
                .progress
                .iter()
                .rev()
                .find_map(|progress| match progress {
                    Progress::Residual {
                        equation: name,
                        initial,
                        ..
                    } if name == equation => Some(*initial),
                    _ => None,
                })
        });
        let outputs = self.case.expected_values(&evidence.outputs);
        Ok(vec![
            solver_finished(
                solution.log.lines().any(|line| line.trim() == "End"),
                "OpenFOAM did not finish the flow solve.",
            )?,
            finite_volume_mesh(Some(self.quality()), &FLOW_MESH_LIMITS)?,
            mass_balance(imbalance, inflow_error, wrong_direction)?,
            convergence(
                "analysis.flow-convergence",
                ["p", "Ux", "Uy", "Uz"]
                    .into_iter()
                    .zip(residuals)
                    .filter(|&(equation, _)| Some(equation) != negligible),
            )?,
            expected_values(&outputs)?,
        ])
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!({
            "relative_mass_imbalance": MASS_IMBALANCE_LIMIT,
            "initial_residual": RESIDUAL_LIMIT
        })
    }

    fn limitations(&self) -> Vec<String> {
        vec!["Steady isothermal Newtonian fluid with no-slip, slip, translating or rotating walls and a uniform pressure on each outlet. Opening fluxes are positive outward.".into()]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        Some(MeshQuality::OpenFoam(self.quality()))
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        FLOW_MESH_LIMITS.failures(&self.quality())
    }
}
