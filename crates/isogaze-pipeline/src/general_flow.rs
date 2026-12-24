use crate::{
    CaseError, FlowCase, FlowCondition, GeneralCase, InletProfile, MeshQuality, Solution,
    SolveError,
    connector::{Connector, ConnectorResult},
    elmer_flow,
    flow::{
        FlowMesh, FlowNumerics, FlowPatch, FlowSetup, InletPressure, InletVelocity, Opening,
        PatchRole,
    },
    flow_outputs,
    general_evidence::{AnalysisEvidence, GeneralEvidence},
    geometry::{Vector, cross, dot, norm, polygon_area_and_centre, scale, subtract, unit},
    mesh_budget::MeshBudget,
    openfoam, openfoam_velocity_check,
    polymesh::PolyMesh,
    verification::{FLOW_MESH_LIMITS, ResultSources},
};
use isogaze_verify::{
    MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_volume_mesh,
        flow::{MASS_IMBALANCE_LIMIT, RESIDUAL_LIMIT, mass_balance},
        solver_finished,
    },
};
use std::path::Path;

mod inlet_pressure;

#[derive(Debug)]
pub(crate) struct GeneralFlow {
    case: GeneralCase,
    setup: FlowSetup,
    declared_inflow: f64,
    wall_flow_scale: f64,
    elmer_mesh: Option<PolyMesh>,
    inlet_pressure: Vec<String>,
}

impl GeneralFlow {
    pub(crate) fn new(
        case: &GeneralCase,
        input: FlowCase,
        source: PolyMesh,
        budget: &mut MeshBudget,
    ) -> Result<Self, SolveError> {
        flow_outputs::require(case, |region| source.patch(region).is_some())?;
        let inlet_pressure = inlet_pressure::affected(case, &input, &source);
        let openings = |wanted: fn(&FlowCondition) -> bool| {
            input
                .boundaries
                .iter()
                .filter(|boundary| wanted(&boundary.condition))
                .count()
        };
        let elmer_mesh = (source.is_tetrahedral()
            && openings(|condition| matches!(condition, FlowCondition::VelocityInlet { .. })) == 1
            && openings(|condition| matches!(condition, FlowCondition::PressureOutlet { .. }))
                == 1)
            .then(|| source.clone());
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
                elmer_mesh,
                inlet_pressure,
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
            elmer_mesh,
            inlet_pressure,
        })
    }

    fn mesh(&self) -> &PolyMesh {
        let FlowMesh::External(mesh) = &self.setup.mesh else {
            unreachable!("general flow uses an exported mesh")
        };
        mesh
    }

    fn quality(&self) -> isogaze_verify::CfdMeshQuality {
        self.mesh().quality()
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
        self.result(
            dataset,
            ResultSources::single(digest)
                .with_previous_velocity(work, self.setup.numerics.iterations)?,
            AnalysisEvidence::Flow {
                patches,
                velocity_change: openfoam_velocity_check::sample(
                    work,
                    self.setup.numerics.iterations,
                    self.mesh().cell_count(),
                )?,
                output_history: crate::flow_settling::pressure_history(
                    &self.case,
                    work,
                    self.setup.numerics.iterations,
                )?,
                elmer_residual: None,
            },
        )
    }

    fn write_elmer(&self, directory: &Path) -> Result<&'static str, SolveError> {
        inlet_pressure::allow_elmer(&self.inlet_pressure)?;
        elmer_flow::write(&self.case.as_duct_flow()?, self.elmer_mesh()?, directory)
    }

    fn read_elmer(
        &self,
        work: &Path,
        log: &str,
        generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        let result = elmer_flow::read(self.elmer_mesh()?, work, log, generation)?;
        self.result(
            result.dataset,
            ResultSources::single(result.digest),
            AnalysisEvidence::Flow {
                patches: result.patches,
                velocity_change: None,
                output_history: Default::default(),
                elmer_residual: Some(result.residual),
            },
        )
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Flow {
            patches,
            velocity_change,
            elmer_residual,
            output_history,
        } = &evidence.details
        else {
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
        let mut balance = PatchBalance::default();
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
            balance.record(&expected.role, flow, flow_scale);
        }
        let inflow_error = if closed {
            balance.wall_leak
        } else {
            (balance.incoming / self.declared_inflow - 1.)
                .abs()
                .max(balance.wall_leak)
        };
        let velocity_scale = self
            .setup
            .patches
            .iter()
            .map(|patch| match &patch.role {
                PatchRole::Inlet { velocity, .. } | PatchRole::MovingWall(velocity) => {
                    match velocity {
                        InletVelocity::Uniform(value) => norm(*value),
                        InletVelocity::PerFace(values) => {
                            values.iter().copied().map(norm).fold(0., f64::max)
                        }
                    }
                }
                _ => 0.,
            })
            .fold(0., f64::max);
        let elmer = solution.provenance.solver == crate::Solver::Elmer;
        let convergence = if elmer {
            isogaze_verify::analysis::flow::convergence(
                "analysis.flow-convergence",
                [("elmer_nonlinear_relative_change", *elmer_residual)],
            )?
        } else {
            openfoam_velocity_check::check(
                "analysis.flow-convergence",
                solution,
                self.setup.numerics.iterations,
                &["p"],
                *velocity_change,
                velocity_scale,
            )?
        };
        let outputs = self.case.expected_values(&evidence.outputs);
        Ok(vec![
            solver_finished(
                if elmer {
                    elmer_flow::finished(&solution.log)
                } else {
                    solution.log.lines().any(|line| line.trim() == "End")
                },
                "The solver did not finish the flow solve.",
            )?,
            finite_volume_mesh(Some(self.quality()), &FLOW_MESH_LIMITS)?,
            mass_balance(imbalance, inflow_error, balance.wrong_direction)?,
            convergence,
            crate::flow_settling::check(output_history, self.case.outputs(), patches)?,
            crate::flow_range::resolution_check(
                self.conditions(),
                self.case
                    .outputs()
                    .iter()
                    .map(|output| output.relative_accuracy)
                    .fold(1., f64::min),
            )?,
            expected_values(&outputs)?,
        ])
    }

    fn inlet_pressure_warning(
        &self,
        studied: Option<&str>,
    ) -> Result<Option<ReportCheck>, SolveError> {
        inlet_pressure::warning(&self.inlet_pressure, studied)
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

    fn conditions(&self) -> isogaze_verify::Conditions {
        use crate::flow_range::{Enclosure, range, separate};
        let mesh = self.mesh();
        let unsupported = || {
            separate(
                "the rectangular duct range needs a developed inlet, an opposite pressure outlet and fixed no-slip side walls",
            )
        };
        let Some(bounds) = Enclosure::of(mesh) else {
            return unsupported();
        };
        let mut inlet = None;
        let mut outlet = None;
        for patch in &self.setup.patches {
            let Some(face) = mesh
                .patches
                .iter()
                .find(|face| face.name.as_str() == patch.name)
            else {
                return unsupported();
            };
            let plane = bounds.plane(mesh, face.faces.start);
            match patch.role {
                PatchRole::Inlet {
                    velocity: InletVelocity::PerFace(_),
                    ..
                } if inlet.is_none() => inlet = plane,
                PatchRole::Outlet { .. } if outlet.is_none() => outlet = plane,
                PatchRole::Wall => continue,
                _ => return unsupported(),
            }
            if !face
                .faces
                .clone()
                .all(|index| bounds.plane(mesh, index) == plane)
            {
                return unsupported();
            }
        }
        let (Some((axis, end)), Some((other, opposite))) = (inlet, outlet) else {
            return unsupported();
        };
        if axis != other
            || end == opposite
            || !self.case.steps()[0].conditions.iter().any(|condition| {
                matches!(
                    condition.kind,
                    crate::general::ConditionKind::VelocityInlet {
                        profile: InletProfile::FullyDeveloped,
                        ..
                    }
                )
            })
        {
            return unsupported();
        }
        let a = bounds.span((axis + 1) % 3);
        let b = bounds.span((axis + 2) % 3);
        let diameter = 2. * a * b / (a + b);
        let speed = self.declared_inflow / (a * b);
        crate::flow_range::resolved(
            range(
                "straight rectangular duct with a developed inlet and stationary walls",
                [
                    (
                        "reynolds_number",
                        speed * diameter / self.setup.kinematic_viscosity_m2_s,
                    ),
                    ("aspect_ratio", a.max(b) / a.min(b)),
                    ("length_to_hydraulic_diameter", bounds.span(axis) / diameter),
                ],
            ),
            bounds
                .wall_cells(mesh, (axis + 1) % 3)
                .min(bounds.wall_cells(mesh, (axis + 2) % 3)),
        )
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        Some(MeshQuality::OpenFoam(self.quality()))
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        FLOW_MESH_LIMITS.failures(&self.quality())
    }
}

impl GeneralFlow {
    fn elmer_mesh(&self) -> Result<&PolyMesh, SolveError> {
        self.elmer_mesh.as_ref().ok_or_else(|| SolveError::Unsupported(
            "Elmer needs a tetrahedral duct mesh with one velocity inlet and one pressure outlet".into()
        ))
    }

    fn result(
        &self,
        dataset: crate::SolvedDataset,
        sources: ResultSources,
        details: AnalysisEvidence,
    ) -> Result<ConnectorResult, SolveError> {
        let AnalysisEvidence::Flow { patches, .. } = &details else {
            unreachable!("the general flow result has flow evidence");
        };
        let outputs = flow_outputs::read(&self.case, patches, 1.)?;
        Ok(ConnectorResult {
            dataset,
            evidence: GeneralEvidence {
                capability: self.case.capability(),
                outputs,
                details,
            },
            sources,
        })
    }
}

#[derive(Default)]
struct PatchBalance {
    incoming: f64,
    wall_leak: f64,
    wrong_direction: bool,
}

impl PatchBalance {
    fn record(&mut self, role: &PatchRole, flow: f64, flow_scale: f64) {
        self.wrong_direction |= match role {
            PatchRole::Inlet { .. } => {
                self.incoming -= flow;
                flow >= 0.
            }
            PatchRole::Outlet { .. } => flow <= 0.,
            PatchRole::Wall | PatchRole::SlipWall | PatchRole::Wedge | PatchRole::MovingWall(_) => {
                self.wall_leak = self.wall_leak.max(flow.abs() / flow_scale);
                false
            }
        };
    }
}

#[test]
fn a_roundoff_flux_is_not_a_reversed_opening_but_real_wall_leaks_fail() {
    use isogaze_verify::Verdict;
    for role in [PatchRole::Wall, PatchRole::SlipWall, PatchRole::Wedge] {
        let mut balance = PatchBalance::default();
        balance.record(&role, 1e-18, 1e-6);
        let result = mass_balance(0., balance.wall_leak, balance.wrong_direction).unwrap();
        assert_eq!(result.outcome.verdict, Verdict::Pass);
        balance.record(&role, 2. * MASS_IMBALANCE_LIMIT * 1e-6, 1e-6);
        let leak = mass_balance(0., balance.wall_leak, balance.wrong_direction).unwrap();
        assert_eq!(leak.outcome.verdict, Verdict::Fail);
    }
}
