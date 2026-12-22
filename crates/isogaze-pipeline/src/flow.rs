use crate::{
    Case, CaseError, FlowCase, FlowCondition, InletProfile, Physics, geometry::*,
    polymesh::PolyMesh,
};

const INLET_CIRCULARITY: f64 = 0.9;
const REFERENCE_AREA_TOLERANCE: f64 = 0.1;
const REFERENCE_LENGTH_TOLERANCE: f64 = 0.01;
const PLANARITY: f64 = 0.999;
const PEAK_SPEED_FACTOR: f64 = 2.2;

#[derive(Debug, Clone)]
pub(crate) enum FlowMesh {
    Wedge {
        radius_m: f64,
        length_m: f64,
        axial_cells: u32,
        radial_cells: u32,
    },
    External(PolyMesh),
}

#[derive(Debug, Clone)]
pub(crate) enum InletVelocity {
    Uniform(Vector),
    PerFace(Vec<Vector>),
}

#[derive(Debug, Clone)]
pub(crate) enum PatchRole {
    Inlet(InletVelocity),
    Outlet { kinematic_pressure: f64 },
    Wall,
    Wedge,
}

#[derive(Debug, Clone)]
pub(crate) struct FlowPatch {
    pub(crate) name: String,
    pub(crate) role: PatchRole,
}

impl PatchRole {
    pub(crate) fn mesh_type(&self) -> &'static str {
        match self {
            Self::Inlet(_) | Self::Outlet { .. } => "patch",
            Self::Wall => "wall",
            Self::Wedge => "wedge",
        }
    }

    pub(crate) fn pressure_type(&self) -> &'static str {
        match self {
            Self::Inlet(_) | Self::Wall => "zeroGradient",
            Self::Outlet { .. } => "fixedValue",
            Self::Wedge => "wedge",
        }
    }

    pub(crate) fn velocity_type(&self) -> &'static str {
        match self {
            Self::Inlet(_) => "fixedValue",
            Self::Outlet { .. } => "zeroGradient",
            Self::Wall => "noSlip",
            Self::Wedge => "wedge",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct FlowNumerics {
    pub(crate) iterations: u32,
    pub(crate) non_orthogonal_correctors: u32,
    pub(crate) pressure_relaxation: f64,
    pub(crate) velocity_relaxation: f64,
    pub(crate) gradient: &'static str,
    pub(crate) interpolation: &'static str,
}

#[derive(Debug, Clone)]
pub(crate) struct FlowSetup {
    pub(crate) mesh: FlowMesh,
    pub(crate) patches: Vec<FlowPatch>,
    pub(crate) density_kg_m3: f64,
    pub(crate) kinematic_viscosity_m2_s: f64,
    pub(crate) initial_velocity: Vector,
    pub(crate) numerics: FlowNumerics,
    pub(crate) expected_pressure_drop_pa: Option<f64>,
    pub(crate) maximum_speed_m_s: Option<f64>,
}

fn hagen_poiseuille(density: f64, viscosity: f64, length: f64, velocity: f64, radius: f64) -> f64 {
    8. * density * viscosity * length * velocity / radius.powi(2)
}

struct Opening {
    area: f64,
    outward: Vector,
    centre: Vector,
    faces: Vec<(Vector, Vector)>,
    rim: f64,
}

impl Opening {
    fn measure(mesh: &PolyMesh, region: &crate::RegionName) -> Result<Self, CaseError> {
        let patch = mesh.patch(region).ok_or_else(|| CaseError::UnknownRegion {
            region: region.to_string(),
        })?;
        let polygons: Vec<_> = patch
            .faces
            .clone()
            .map(|face| mesh.face_points(face))
            .collect();
        let faces: Vec<_> = polygons
            .iter()
            .map(|points| polygon_area_and_centre(points))
            .collect();
        let vector = faces.iter().fold([0.; 3], |sum, (area, _)| add(sum, *area));
        let surface: f64 = faces.iter().map(|(area, _)| norm(*area)).sum();
        let unsuitable = |detail: &str| CaseError::UnsuitableRegion {
            region: region.to_string(),
            detail: detail.into(),
        };
        let outward = unit(vector)
            .filter(|_| norm(vector) >= PLANARITY * surface)
            .ok_or_else(|| unsuitable("an inlet or outlet must be a flat face"))?;
        let centre = scale(
            faces.iter().fold([0.; 3], |sum, (area, centre)| {
                add(sum, scale(*centre, norm(*area)))
            }),
            1. / surface,
        );
        let rim = polygons
            .iter()
            .flatten()
            .map(|&point| norm(subtract(point, centre)))
            .fold(0., f64::max);
        Ok(Self {
            area: norm(vector),
            outward,
            centre,
            faces,
            rim,
        })
    }

    fn developed_profile(
        &self,
        region: &crate::RegionName,
        mean_velocity: f64,
    ) -> Result<Vec<Vector>, CaseError> {
        if self.area < INLET_CIRCULARITY * std::f64::consts::PI * self.rim.powi(2) {
            return Err(CaseError::UnsuitableRegion {
                region: region.to_string(),
                detail: "a fully developed profile needs a circular inlet".into(),
            });
        }
        let shape: Vec<f64> = self
            .faces
            .iter()
            .map(|(_, centre)| 1. - (norm(subtract(*centre, self.centre)) / self.rim).powi(2))
            .collect();
        let flow: f64 = self
            .faces
            .iter()
            .zip(&shape)
            .map(|((area, _), value)| value * dot(*area, self.outward))
            .sum();
        let peak = mean_velocity * self.area / flow;
        Ok(shape
            .into_iter()
            .map(|value| scale(self.outward, -peak * value))
            .collect())
    }
}

impl FlowSetup {
    pub(crate) fn structured(case: &Case) -> Option<Self> {
        let Physics::Pipe {
            radius_m,
            length_m,
            density_kg_m3,
            kinematic_viscosity_m2_s,
            inlet_mean_velocity_m_s,
            axial_cells,
            radial_cells,
            iterations,
        } = case.physics
        else {
            return None;
        };
        let velocity = [inlet_mean_velocity_m_s, 0., 0.];
        let patches = [
            ("inlet", PatchRole::Inlet(InletVelocity::Uniform(velocity))),
            (
                "outlet",
                PatchRole::Outlet {
                    kinematic_pressure: 0.,
                },
            ),
            ("wall", PatchRole::Wall),
            ("wedgeMinus", PatchRole::Wedge),
            ("wedgePlus", PatchRole::Wedge),
        ]
        .into_iter()
        .map(|(name, role)| FlowPatch {
            name: name.into(),
            role,
        })
        .collect();
        Some(Self {
            mesh: FlowMesh::Wedge {
                radius_m,
                length_m,
                axial_cells,
                radial_cells,
            },
            patches,
            density_kg_m3,
            kinematic_viscosity_m2_s,
            initial_velocity: velocity,
            numerics: FlowNumerics {
                iterations,
                non_orthogonal_correctors: 0,
                pressure_relaxation: 0.3,
                velocity_relaxation: 0.7,
                gradient: "Gauss linear",
                interpolation: "linear",
            },
            expected_pressure_drop_pa: Some(hagen_poiseuille(
                density_kg_m3,
                kinematic_viscosity_m2_s,
                length_m,
                inlet_mean_velocity_m_s,
                radius_m,
            )),
            maximum_speed_m_s: Some(PEAK_SPEED_FACTOR * inlet_mean_velocity_m_s),
        })
    }

    pub(crate) fn external(case: &FlowCase, mesh: PolyMesh) -> Result<Self, CaseError> {
        let opening = |wanted: fn(&FlowCondition) -> bool| {
            let boundary = case
                .boundaries
                .iter()
                .find(|boundary| wanted(&boundary.condition))
                .expect("a validated flow case has one inlet and one outlet");
            Opening::measure(&mesh, &boundary.region)
        };
        let inlet = opening(|condition| matches!(condition, FlowCondition::VelocityInlet { .. }))?;
        let outlet =
            opening(|condition| matches!(condition, FlowCondition::PressureOutlet { .. }))?;
        case.require_laminar("the inlet area", (inlet.area / std::f64::consts::PI).sqrt())?;

        let velocity = case.inlet_velocity();
        let initial_velocity = scale(inlet.outward, -velocity);
        let patches = case
            .boundaries
            .iter()
            .map(|boundary| {
                let role = match boundary.condition {
                    FlowCondition::VelocityInlet {
                        mean_velocity_m_s,
                        profile,
                    } => PatchRole::Inlet(match profile {
                        InletProfile::Uniform => InletVelocity::Uniform(initial_velocity),
                        InletProfile::FullyDeveloped => InletVelocity::PerFace(
                            inlet.developed_profile(&boundary.region, mean_velocity_m_s)?,
                        ),
                    }),
                    FlowCondition::PressureOutlet { gauge_pressure_pa } => PatchRole::Outlet {
                        kinematic_pressure: gauge_pressure_pa / case.fluid.density_kg_m3,
                    },
                    FlowCondition::NoSlipWall => PatchRole::Wall,
                };
                Ok(FlowPatch {
                    name: boundary.region.to_string(),
                    role,
                })
            })
            .collect::<Result<_, CaseError>>()?;

        if let Some(reference) = case.reference {
            let circle = std::f64::consts::PI * reference.radius_m.powi(2);
            for (name, area) in [("inlet", inlet.area), ("outlet", outlet.area)] {
                if (area / circle - 1.).abs() > REFERENCE_AREA_TOLERANCE {
                    return Err(CaseError::InconsistentReference {
                        field: "reference.radius_m",
                        detail: format!(
                            "the {name} area is {area:.4e} m² and the reference circle is {circle:.4e} m²"
                        ),
                    });
                }
            }
            let span = subtract(outlet.centre, inlet.centre);
            let length = norm(span);
            let straight = dot(span, inlet.outward) <= -PLANARITY * length
                && dot(span, outlet.outward) >= PLANARITY * length;
            if !straight || (length / reference.length_m - 1.).abs() > REFERENCE_LENGTH_TOLERANCE {
                return Err(CaseError::InconsistentReference {
                    field: "reference.length_m",
                    detail: format!(
                        "the inlet and outlet must face each other {} m apart, and the mesh has {length:.4e} m between them",
                        reference.length_m
                    ),
                });
            }
        }
        Ok(Self {
            mesh: FlowMesh::External(mesh),
            patches,
            density_kg_m3: case.fluid.density_kg_m3,
            kinematic_viscosity_m2_s: case.fluid.kinematic_viscosity_m2_s,
            initial_velocity,
            numerics: FlowNumerics {
                iterations: case.solver.iterations,
                non_orthogonal_correctors: case.solver.non_orthogonal_correctors,
                pressure_relaxation: case.solver.pressure_relaxation,
                velocity_relaxation: case.solver.velocity_relaxation,
                gradient: "pointCellsLeastSquares",
                interpolation: "skewCorrected linear",
            },
            expected_pressure_drop_pa: case.reference.map(|reference| {
                hagen_poiseuille(
                    case.fluid.density_kg_m3,
                    case.fluid.kinematic_viscosity_m2_s,
                    reference.length_m,
                    velocity,
                    reference.radius_m,
                )
            }),
            maximum_speed_m_s: case.reference.map(|_| PEAK_SPEED_FACTOR * velocity),
        })
    }

    pub(crate) fn inlet(&self) -> &FlowPatch {
        self.find(|role| matches!(role, PatchRole::Inlet(_)))
    }

    pub(crate) fn outlet(&self) -> &FlowPatch {
        self.find(|role| matches!(role, PatchRole::Outlet { .. }))
    }

    fn find(&self, wanted: fn(&PatchRole) -> bool) -> &FlowPatch {
        self.patches
            .iter()
            .find(|patch| wanted(&patch.role))
            .expect("a flow setup has one inlet and one outlet")
    }
}
