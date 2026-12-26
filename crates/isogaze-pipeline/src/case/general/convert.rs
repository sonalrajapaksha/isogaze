use super::*;
use crate::{
    BuiltMesh, Case, CaseDocument, CaseError, FlowCase, FlowCondition, Physics, Problem, SolidCase,
    SolidCondition, SolveError,
    built_mesh::{Block, BlockFace, HexahedronOrder, Layer, PipeWedge},
    flow::hagen_poiseuille,
    solid::cantilever_deflection,
};

const V1_SECTION_DIVISIONS: u32 = 2;
const V1_FLOW: OpenFoamSettings = OpenFoamSettings {
    iterations: 1,
    non_orthogonal_correctors: 0,
    pressure_relaxation: 0.3,
    velocity_relaxation: 0.7,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ConvertedCase {
    pub case: GeneralCase,
    pub mesh: Option<BuiltMesh>,
}

fn name(text: &str) -> RegionName {
    RegionName::new("name", text).expect("a fixed name is valid")
}

impl CaseDocument {
    pub fn to_general(&self) -> Result<ConvertedCase, SolveError> {
        let (draft, mesh) = match self {
            Self::General(case) => {
                return Ok(ConvertedCase {
                    case: case.clone(),
                    mesh: None,
                });
            }
            Self::Structured(case) => {
                let (draft, mesh) = structured(case);
                (draft, Some(mesh))
            }
            Self::External(case) => (
                match case.problem() {
                    Problem::LaminarPipeFlow(flow) => external_flow(flow),
                    Problem::LinearStaticCantilever(solid) => external_solid(solid),
                },
                None,
            ),
        };
        let bytes =
            serde_json::to_vec(&draft).map_err(|error| CaseError::Malformed(error.to_string()))?;
        Ok(ConvertedCase {
            case: GeneralCase::parse(&bytes)?,
            mesh,
        })
    }
}

fn draft(
    intent: &str,
    materials: Vec<Material>,
    regions: Vec<Vec<RegionName>>,
    step: Step,
    outputs: Vec<Output>,
    engine: EngineSettings,
) -> GeneralCase {
    let bodies: Vec<Body> = materials
        .iter()
        .zip(regions)
        .enumerate()
        .map(|(index, (material, regions))| Body {
            name: name(&format!("body{}", index + 1)),
            regions,
            material: material.name.clone(),
            section: None,
            solid_order: None,
            plies: Vec::new(),
            initial_temperature_k: None,
            orientation: None,
        })
        .collect();
    let interactions = if bodies.len() > 1 {
        vec![Interaction::Bonded {
            bodies: bodies.iter().map(|body| body.name.clone()).collect(),
        }]
    } else {
        Vec::new()
    };
    GeneralCase {
        version: VERSION,
        intent: intent.into(),
        materials,
        bodies,
        interactions,
        steps: vec![step],
        outputs,
        engine,
        capability: Capability::LinearStaticSolid,
    }
}

fn solid_material(index: usize, young_modulus_pa: f64, poisson_ratio: f64) -> Material {
    Material {
        name: name(&format!("material{}", index + 1)),
        density_kg_m3: None,
        elastic: Some(Elastic {
            young_modulus_pa,
            poisson_ratio,
        }),
        plastic: None,
        thermal: None,
        expansion: None,
        fluid: None,
        fatigue: None,
        origin: None,
        elastic_temperature: None,
        orthotropic: None,
        anisotropic: None,
        creep: None,
        rate_dependent: None,
        hyperelastic: None,
        hyperfoam: None,
        viscoelastic: None,
        user_law: None,
    }
}

fn fluid_material(density_kg_m3: f64, kinematic_viscosity_m2_s: f64) -> Material {
    Material {
        name: name("fluid1"),
        density_kg_m3: Some(density_kg_m3),
        elastic: None,
        plastic: None,
        thermal: None,
        expansion: None,
        fluid: Some(FluidLaw {
            kinematic_viscosity_m2_s,
            prandtl_number: None,
            volume_expansion_per_k: None,
        }),
        fatigue: None,
        origin: None,
        elastic_temperature: None,
        orthotropic: None,
        anisotropic: None,
        creep: None,
        rate_dependent: None,
        hyperelastic: None,
        hyperfoam: None,
        viscoelastic: None,
        user_law: None,
    }
}

fn on(region: &RegionName, kind: ConditionKind) -> Condition {
    Condition {
        target: Target::Region(region.clone()),
        kind,
        history: Vec::new(),
    }
}

fn static_step(conditions: Vec<Condition>) -> Step {
    Step {
        name: name("load"),
        after: None,
        analysis: Analysis::Static {
            displacement: DisplacementTheory::Small,
            increments: None,
            dynamic_start_s: None,
        },
        conditions,
    }
}

fn flow_step(conditions: Vec<Condition>) -> Step {
    Step {
        name: name("flow"),
        after: None,
        analysis: Analysis::SteadyFlow,
        conditions,
    }
}

fn tip_deflection(
    region: &RegionName,
    force_n: [f64; 3],
    [length, width, height]: [f64; 3],
    young_modulus_pa: f64,
    relative_tolerance: f64,
) -> Output {
    let force = crate::geometry::norm(force_n);
    let size = cantilever_deflection(force, length, young_modulus_pa, width, height);
    let along: Vec<_> = [VectorComponent::X, VectorComponent::Y, VectorComponent::Z]
        .into_iter()
        .zip(force_n)
        .filter(|(_, value)| *value != 0.)
        .collect();
    let (component, value) = match along.as_slice() {
        [(component, value)] => (*component, size.copysign(*value)),
        _ => (VectorComponent::Magnitude, size),
    };
    Output {
        name: name("tip-deflection"),
        step: None,
        quantity: Quantity::Displacement {
            place: Place::Region {
                region: region.clone(),
                statistic: Statistic::Mean,
            },
            component,
        },
        relative_accuracy: relative_tolerance,
        expected: Some(Expected {
            value,
            relative_tolerance,
            source: format!(
                "Euler-Bernoulli tip deflection of a cantilever, length {length} m, width {width} m, height {height} m"
            ),
        }),
    }
}

fn pressure_loss(
    from: &RegionName,
    to: &RegionName,
    value: f64,
    [radius, length]: [f64; 2],
    relative_tolerance: f64,
) -> Output {
    Output {
        name: name("pressure-loss"),
        step: None,
        quantity: Quantity::PressureDrop {
            from: from.clone(),
            to: to.clone(),
        },
        relative_accuracy: relative_tolerance,
        expected: Some(Expected {
            value,
            relative_tolerance,
            source: format!(
                "Hagen-Poiseuille pressure loss of a round pipe, radius {radius} m, length {length} m"
            ),
        }),
    }
}

fn structured(case: &Case) -> (GeneralCase, BuiltMesh) {
    match case.physics {
        Physics::Cantilever {
            length_m,
            width_m,
            height_m,
            young_modulus_pa,
            poisson_ratio,
            tip_force_n,
            axial_elements,
        } => {
            let [root, tip] = ["ROOT", "TIP"].map(name);
            let force_n = [0., 0., -tip_force_n];
            let mesh = BuiltMesh::of_block(Block {
                origin_m: [0., -width_m / 2., -height_m / 2.],
                size_m: [length_m, width_m, height_m],
                divisions: [axial_elements, V1_SECTION_DIVISIONS],
                layers: vec![Layer {
                    name: "beam".into(),
                    divisions: V1_SECTION_DIVISIONS,
                }],
                element: HexahedronOrder::Hexahedron8,
                faces: [
                    (BlockFace::XMin, root.to_string()),
                    (BlockFace::XMax, tip.to_string()),
                ]
                .into(),
                lines: Vec::new(),
                grading: None,
            });
            let output = tip_deflection(
                &tip,
                force_n,
                [length_m, width_m, height_m],
                young_modulus_pa,
                case.reference_relative_tolerance,
            );
            let step = static_step(vec![
                on(&root, ConditionKind::Fixed { axes: [true; 3] }),
                on(&tip, ConditionKind::SurfaceForce { force_n }),
            ]);
            (
                draft(
                    "Find the tip deflection of a cantilever. Converted from a version 1 case.",
                    vec![solid_material(0, young_modulus_pa, poisson_ratio)],
                    vec![vec![name("beam")]],
                    step,
                    vec![output],
                    EngineSettings::default(),
                ),
                mesh,
            )
        }
        Physics::Pipe {
            radius_m,
            length_m,
            density_kg_m3,
            kinematic_viscosity_m2_s,
            inlet_mean_velocity_m_s,
            axial_cells,
            radial_cells,
            iterations,
        } => {
            let [inlet, outlet, wall] = ["inlet", "outlet", "wall"].map(name);
            let step = flow_step(vec![
                on(
                    &inlet,
                    ConditionKind::VelocityInlet {
                        mean_velocity_m_s: inlet_mean_velocity_m_s,
                        profile: crate::InletProfile::Uniform,
                    },
                ),
                on(
                    &outlet,
                    ConditionKind::PressureOutlet {
                        gauge_pressure_pa: 0.,
                    },
                ),
                on(&wall, ConditionKind::NoSlipWall),
            ]);
            let output = pressure_loss(
                &inlet,
                &outlet,
                hagen_poiseuille(
                    density_kg_m3,
                    kinematic_viscosity_m2_s,
                    length_m,
                    inlet_mean_velocity_m_s,
                    radius_m,
                ),
                [radius_m, length_m],
                case.reference_relative_tolerance,
            );
            (
                draft(
                    "Find the pressure loss of a round pipe. Converted from a version 1 case.",
                    vec![fluid_material(density_kg_m3, kinematic_viscosity_m2_s)],
                    vec![vec![name("fluid")]],
                    step,
                    vec![output],
                    EngineSettings {
                        calculix: None,
                        open_foam: Some(OpenFoamSettings {
                            iterations,
                            ..V1_FLOW
                        }),
                    },
                ),
                BuiltMesh::of_pipe(PipeWedge {
                    radius_m,
                    length_m,
                    axial_cells,
                    radial_cells,
                }),
            )
        }
    }
}

fn external_solid(case: &SolidCase) -> GeneralCase {
    let conditions = case
        .boundaries
        .iter()
        .map(|boundary| {
            let kind = match boundary.condition {
                SolidCondition::Fixed { axes } => ConditionKind::Fixed { axes },
                SolidCondition::SurfaceForce { force_n } => ConditionKind::SurfaceForce { force_n },
                SolidCondition::TractionFree => ConditionKind::Free,
            };
            on(&boundary.region, kind)
        })
        .collect();
    let loaded = case.boundaries.iter().find_map(|b| match b.condition {
        SolidCondition::SurfaceForce { force_n } => Some((&b.region, force_n)),
        _ => None,
    });
    let outputs = case
        .reference
        .zip(loaded)
        .map(|(reference, (region, force_n))| {
            tip_deflection(
                region,
                force_n,
                [reference.length_m, reference.width_m, reference.height_m],
                case.materials[0].young_modulus_pa,
                reference.relative_tolerance,
            )
        })
        .into_iter()
        .collect();
    draft(
        "Find the deflection of a solid under a load. Converted from a version 2 case.",
        case.materials
            .iter()
            .enumerate()
            .map(|(index, law)| solid_material(index, law.young_modulus_pa, law.poisson_ratio))
            .collect(),
        case.materials
            .iter()
            .map(|law| law.regions.clone())
            .collect(),
        static_step(conditions),
        outputs,
        EngineSettings {
            calculix: Some(CalculixSettings {
                equation_solver: case.solver.equation_solver,
            }),
            open_foam: None,
        },
    )
}

fn external_flow(case: &FlowCase) -> GeneralCase {
    let conditions = case
        .boundaries
        .iter()
        .map(|boundary| {
            let kind = match boundary.condition {
                FlowCondition::VelocityInlet {
                    mean_velocity_m_s,
                    profile,
                } => ConditionKind::VelocityInlet {
                    mean_velocity_m_s,
                    profile,
                },
                FlowCondition::PressureOutlet { gauge_pressure_pa } => {
                    ConditionKind::PressureOutlet { gauge_pressure_pa }
                }
                FlowCondition::NoSlipWall => ConditionKind::NoSlipWall,
                FlowCondition::SlipWall => ConditionKind::SlipWall,
                FlowCondition::MovingWall { velocity_m_s } => {
                    ConditionKind::MovingWall { velocity_m_s }
                }
                FlowCondition::RotatingWall {
                    origin_m,
                    axis,
                    rad_s,
                } => ConditionKind::RotatingWall {
                    origin_m,
                    axis,
                    rad_s,
                },
            };
            on(&boundary.region, kind)
        })
        .collect();
    let find = |wanted: fn(&FlowCondition) -> bool| {
        case.boundaries
            .iter()
            .find(|boundary| wanted(&boundary.condition))
            .map(|boundary| &boundary.region)
    };
    let openings = find(|c| matches!(c, FlowCondition::VelocityInlet { .. }))
        .zip(find(|c| matches!(c, FlowCondition::PressureOutlet { .. })));
    let outputs = case
        .reference
        .zip(openings)
        .map(|(reference, (inlet, outlet))| {
            pressure_loss(
                inlet,
                outlet,
                hagen_poiseuille(
                    case.fluid.density_kg_m3,
                    case.fluid.kinematic_viscosity_m2_s,
                    reference.length_m,
                    case.inlet_velocity(),
                    reference.radius_m,
                ),
                [reference.radius_m, reference.length_m],
                reference.relative_tolerance,
            )
        })
        .into_iter()
        .collect();
    draft(
        "Find the pressure loss of a laminar flow. Converted from a version 2 case.",
        vec![fluid_material(
            case.fluid.density_kg_m3,
            case.fluid.kinematic_viscosity_m2_s,
        )],
        vec![case.fluid.regions.clone()],
        flow_step(conditions),
        outputs,
        EngineSettings {
            calculix: None,
            open_foam: Some(OpenFoamSettings {
                iterations: case.solver.iterations,
                non_orthogonal_correctors: case.solver.non_orthogonal_correctors,
                pressure_relaxation: case.solver.pressure_relaxation,
                velocity_relaxation: case.solver.velocity_relaxation,
            }),
        },
    )
}

impl GeneralCase {
    pub(crate) fn as_duct_flow(&self) -> Result<FlowCase, CaseError> {
        let [body] = self.bodies.as_slice() else {
            return Err(CaseError::UnsupportedAnalysis(
                "a flow through several fluid bodies".into(),
            ));
        };
        let material = self.material_of(body);
        let (Some(density_kg_m3), Some(law)) = (material.density_kg_m3, material.fluid) else {
            unreachable!("a parsed flow case has a fluid with a density")
        };
        let mut boundaries = Vec::new();
        for condition in &self.steps[0].conditions {
            let Target::Region(region) = &condition.target else {
                unreachable!("a flow condition acts on a region")
            };
            boundaries.push(crate::FlowBoundary {
                region: region.clone(),
                condition: match condition.kind {
                    ConditionKind::VelocityInlet {
                        mean_velocity_m_s,
                        profile,
                    } => FlowCondition::VelocityInlet {
                        mean_velocity_m_s,
                        profile,
                    },
                    ConditionKind::PressureOutlet { gauge_pressure_pa } => {
                        FlowCondition::PressureOutlet { gauge_pressure_pa }
                    }
                    ConditionKind::NoSlipWall => FlowCondition::NoSlipWall,
                    ConditionKind::SlipWall => FlowCondition::SlipWall,
                    ConditionKind::MovingWall { velocity_m_s } => {
                        FlowCondition::MovingWall { velocity_m_s }
                    }
                    ConditionKind::RotatingWall {
                        origin_m,
                        axis,
                        rad_s,
                    } => FlowCondition::RotatingWall {
                        origin_m,
                        axis,
                        rad_s,
                    },
                    other => {
                        return Err(CaseError::UnsupportedAnalysis(format!(
                            "the condition {} in steady laminar flow",
                            other.name()
                        )));
                    }
                },
            });
        }
        let settings = self.engine.open_foam.unwrap_or(OpenFoamSettings {
            iterations: 1000,
            non_orthogonal_correctors: 1,
            ..V1_FLOW
        });
        Ok(FlowCase {
            fluid: crate::Fluid {
                regions: body.regions.clone(),
                density_kg_m3,
                kinematic_viscosity_m2_s: law.kinematic_viscosity_m2_s,
            },
            boundaries,
            solver: crate::FlowSolver {
                iterations: settings.iterations,
                non_orthogonal_correctors: settings.non_orthogonal_correctors,
                pressure_relaxation: settings.pressure_relaxation,
                velocity_relaxation: settings.velocity_relaxation,
            },
            reference: None,
        })
    }

    pub(crate) fn as_wedge_flow(
        &self,
        pipe: &PipeWedge,
    ) -> Result<(Case, crate::InletProfile), SolveError> {
        let flow = self.as_duct_flow()?;
        let has_wedge_settings = flow.solver.non_orthogonal_correctors
            == V1_FLOW.non_orthogonal_correctors
            && flow.solver.pressure_relaxation == V1_FLOW.pressure_relaxation
            && flow.solver.velocity_relaxation == V1_FLOW.velocity_relaxation;
        let is_plain = flow
            .boundaries
            .iter()
            .all(|boundary| match boundary.condition {
                FlowCondition::VelocityInlet { .. } => boundary.region.as_str() == "inlet",
                FlowCondition::PressureOutlet { gauge_pressure_pa } => {
                    boundary.region.as_str() == "outlet" && gauge_pressure_pa == 0.
                }
                FlowCondition::NoSlipWall => boundary.region.as_str() == "wall",
                _ => false,
            });
        crate::flow_outputs::require(self, |region| {
            ["inlet", "outlet", "wall"].contains(&region.as_str())
        })?;
        if !has_wedge_settings || !is_plain {
            return Err(CaseError::UnsupportedAnalysis(
                "a pipe wedge with other settings than a uniform or fully developed velocity at inlet, zero pressure at outlet, a wall, no correctors and the relaxation factors 0.3 and 0.7".into(),
            )
            .into());
        }
        let case = Case {
            version: 1,
            physics: Physics::Pipe {
                radius_m: pipe.radius_m,
                length_m: pipe.length_m,
                density_kg_m3: flow.fluid.density_kg_m3,
                kinematic_viscosity_m2_s: flow.fluid.kinematic_viscosity_m2_s,
                inlet_mean_velocity_m_s: flow.inlet_velocity(),
                axial_cells: pipe.axial_cells,
                radial_cells: pipe.radial_cells,
                iterations: flow.solver.iterations,
            },
            reference_relative_tolerance: self
                .outputs
                .first()
                .and_then(|output| output.expected.as_ref())
                .map_or(0.05, |expected| expected.relative_tolerance),
        };
        case.validate()?;
        let profile = flow
            .boundaries
            .iter()
            .find_map(|boundary| match boundary.condition {
                FlowCondition::VelocityInlet { profile, .. } => Some(profile),
                _ => None,
            })
            .ok_or_else(|| SolveError::InvalidCase("The pipe needs an inlet".into()))?;
        Ok((case, profile))
    }
}
