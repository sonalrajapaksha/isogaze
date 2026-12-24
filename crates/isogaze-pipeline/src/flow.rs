use crate::{
    Case, CaseError, DISK_BYTES, FlowCase, FlowCondition, InletProfile, Physics, SolveError,
    SolvedDataset, geometry::*, mesh_budget::MeshBudget, polymesh::PolyMesh,
    section::MeshedSection, solved_dataset,
};
use isogaze_verify::ReferenceSection;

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

#[derive(Debug, Clone, Copy)]
pub(crate) enum InletPressure {
    CopiedFromCell,
    ExtrapolatedFromMomentum,
}

#[derive(Debug, Clone)]
pub(crate) enum PatchRole {
    Inlet {
        velocity: InletVelocity,
        pressure: InletPressure,
    },
    Outlet {
        kinematic_pressure: f64,
    },
    Wall,
    SlipWall,
    MovingWall(InletVelocity),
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
            Self::Inlet { .. } | Self::Outlet { .. } => "patch",
            Self::Wall | Self::SlipWall | Self::MovingWall(_) => "wall",
            Self::Wedge => "wedge",
        }
    }

    pub(crate) fn pressure_type(&self) -> &'static str {
        match self {
            Self::Inlet {
                pressure: InletPressure::ExtrapolatedFromMomentum,
                ..
            } => "fixedFluxExtrapolatedPressure",
            Self::Inlet { .. } | Self::Wall | Self::SlipWall | Self::MovingWall(_) => {
                "zeroGradient"
            }
            Self::Outlet { .. } => "fixedValue",
            Self::Wedge => "wedge",
        }
    }

    pub(crate) fn velocity_type(&self) -> &'static str {
        match self {
            Self::Inlet { .. } => "fixedValue",
            Self::Outlet { .. } => "zeroGradient",
            Self::Wall => "noSlip",
            Self::SlipWall => "slip",
            Self::MovingWall(_) => "fixedValue",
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
    pub(crate) convection: &'static str,
    pub(crate) pressure_solver: &'static str,
}

#[derive(Debug, Clone)]
pub(crate) struct FlowSetup {
    pub(crate) mesh: FlowMesh,
    pub(crate) on_median_dual: bool,
    pub(crate) patches: Vec<FlowPatch>,
    pub(crate) density_kg_m3: f64,
    pub(crate) kinematic_viscosity_m2_s: f64,
    pub(crate) initial_velocity: Vector,
    pub(crate) numerics: FlowNumerics,
    pub(crate) expected_pressure_drop_pa: Option<f64>,
    pub(crate) reference_section: Option<ReferenceSection>,
    pub(crate) maximum_speed_m_s: Option<f64>,
}

pub(crate) fn hagen_poiseuille(
    density: f64,
    viscosity: f64,
    length: f64,
    velocity: f64,
    radius: f64,
) -> f64 {
    8. * density * viscosity * length * velocity / radius.powi(2)
}

fn faceting_area(rim_edges: &[f64], radius: f64) -> f64 {
    rim_edges
        .iter()
        .map(|chord| {
            let angle = 2. * (chord / (2. * radius)).asin();
            radius.powi(2) * (angle - angle.sin()) / 2.
        })
        .sum()
}

pub(crate) struct Opening {
    area: f64,
    outward: Vector,
    centre: Vector,
    polygons: Vec<(Vec<usize>, Vec<Vector>)>,
    rim_edges: Vec<f64>,
}

impl Opening {
    pub(crate) fn measure(mesh: &PolyMesh, region: &crate::RegionName) -> Result<Self, CaseError> {
        let patch = mesh.patch(region).ok_or_else(|| CaseError::UnknownRegion {
            region: region.to_string(),
        })?;
        let polygons: Vec<_> = patch
            .faces
            .clone()
            .map(|face| (mesh.face_corners(face).to_vec(), mesh.face_points(face)))
            .collect();
        let faces: Vec<_> = polygons
            .iter()
            .map(|(_, points)| polygon_area_and_centre(points))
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
        Ok(Self {
            area: norm(vector),
            outward,
            centre,
            polygons,
            rim_edges: mesh.rim_edges(patch),
        })
    }

    pub(crate) fn developed_profile(
        &self,
        region: &crate::RegionName,
        mean_velocity: f64,
        budget: &MeshBudget,
    ) -> Result<Vec<Vector>, CaseError> {
        let shape = MeshedSection::new(&self.polygons)
            .developed_shape(budget)?
            .ok_or_else(|| CaseError::UnsuitableRegion {
                region: region.to_string(),
                detail: "the solve for fully developed flow on the meshed inlet did not converge to a forward flow".into(),
            })?;
        let flow: f64 = self
            .polygons
            .iter()
            .zip(&shape)
            .map(|((_, points), value)| {
                value * dot(polygon_area_and_centre(points).0, self.outward)
            })
            .sum();
        let scaling = mean_velocity * self.area / flow;
        Ok(shape
            .into_iter()
            .map(|value| scale(self.outward, -scaling * value))
            .collect())
    }
}

impl FlowSetup {
    pub(crate) fn whole_to_modelled(&self) -> f64 {
        match self.mesh {
            FlowMesh::Wedge { .. } => {
                std::f64::consts::TAU / crate::verification::WEDGE_ANGLE_DEG.to_radians().sin()
            }
            FlowMesh::External(_) => 1.,
        }
    }

    pub(crate) fn require_own_result(&self, dataset: &SolvedDataset) -> Result<(), SolveError> {
        let is_own = match &self.mesh {
            FlowMesh::Wedge {
                axial_cells,
                radial_cells,
                ..
            } => {
                dataset.cells.types.len() as u64
                    == u64::from(*axial_cells) * u64::from(*radial_cells)
            }
            FlowMesh::External(mesh) => dataset.matches(mesh),
        };
        if is_own {
            Ok(())
        } else {
            Err(SolveError::Failed(
                "result mesh does not match the case".into(),
            ))
        }
    }

    pub(crate) fn require_storable_result(&self) -> Result<(), SolveError> {
        match &self.mesh {
            FlowMesh::External(mesh) if mesh.has_polyhedra() => {
                solved_dataset::require_room(mesh, DISK_BYTES)
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn set_pipe_profile(&mut self, radial_cells: u32) -> Result<(), SolveError> {
        let inlet = self
            .patches
            .iter_mut()
            .find(|patch| patch.name == "inlet")
            .ok_or_else(|| SolveError::InvalidCase("A pipe profile requires an inlet".into()))?;
        let speeds = annular_average(self.initial_velocity[0], radial_cells);
        inlet.role = PatchRole::Inlet {
            velocity: InletVelocity::PerFace(speeds),
            pressure: InletPressure::ExtrapolatedFromMomentum,
        };
        Ok(())
    }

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
            (
                "inlet",
                PatchRole::Inlet {
                    velocity: InletVelocity::Uniform(velocity),
                    pressure: InletPressure::CopiedFromCell,
                },
            ),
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
            on_median_dual: false,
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
                convection: "linearUpwind grad(U)",
                pressure_solver: "solver GAMG; smoother GaussSeidel;",
            },
            expected_pressure_drop_pa: Some(hagen_poiseuille(
                density_kg_m3,
                kinematic_viscosity_m2_s,
                length_m,
                inlet_mean_velocity_m_s,
                radius_m,
            )),
            reference_section: None,
            maximum_speed_m_s: Some(PEAK_SPEED_FACTOR * inlet_mean_velocity_m_s),
        })
    }

    pub(crate) fn external(
        case: &FlowCase,
        source: PolyMesh,
        budget: &mut MeshBudget,
    ) -> Result<Self, CaseError> {
        let opening = |mesh: &PolyMesh, wanted: fn(&FlowCondition) -> bool| {
            let boundary = case
                .boundaries
                .iter()
                .find(|boundary| wanted(&boundary.condition))
                .expect("a validated flow case has one inlet and one outlet");
            Opening::measure(mesh, &boundary.region)
        };
        let is_inlet =
            |condition: &FlowCondition| matches!(condition, FlowCondition::VelocityInlet { .. });
        let inlet = opening(&source, is_inlet)?;
        let outlet = opening(&source, |condition| {
            matches!(condition, FlowCondition::PressureOutlet { .. })
        })?;
        case.require_laminar("the inlet area", (inlet.area / std::f64::consts::PI).sqrt())?;

        let on_median_dual = source.is_tetrahedral();
        let mesh = if on_median_dual {
            source.median_dual(budget)?
        } else {
            source
        };
        let solved_inlet = opening(&mesh, is_inlet)?;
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
                    } => PatchRole::Inlet {
                        velocity: match profile {
                            InletProfile::Uniform => InletVelocity::Uniform(initial_velocity),
                            InletProfile::FullyDeveloped => {
                                InletVelocity::PerFace(solved_inlet.developed_profile(
                                    &boundary.region,
                                    mean_velocity_m_s,
                                    budget,
                                )?)
                            }
                        },
                        pressure: InletPressure::ExtrapolatedFromMomentum,
                    },
                    FlowCondition::PressureOutlet { gauge_pressure_pa } => PatchRole::Outlet {
                        kinematic_pressure: gauge_pressure_pa / case.fluid.density_kg_m3,
                    },
                    FlowCondition::NoSlipWall => PatchRole::Wall,
                    _ => {
                        return Err(CaseError::UnsupportedAnalysis(
                            "a nonstationary or slipping wall in a legacy flow case".into(),
                        ));
                    }
                };
                Ok(FlowPatch {
                    name: boundary.region.to_string(),
                    role,
                })
            })
            .collect::<Result<_, CaseError>>()?;

        let mut reference_section = None;
        if let Some(reference) = case.reference {
            let circle = std::f64::consts::PI * reference.radius_m.powi(2);
            let mut allowed_differences = [0.; 2];
            for ((name, opening), recorded) in [("inlet", &inlet), ("outlet", &outlet)]
                .into_iter()
                .zip(&mut allowed_differences)
            {
                let area = opening.area;
                let allowed = faceting_area(&opening.rim_edges, reference.radius_m)
                    + 2. * COORDINATE_ROUNDING * circle;
                *recorded = allowed;
                let explained = (area - circle).abs() <= allowed;
                if !explained {
                    return Err(CaseError::InconsistentReference {
                        field: "reference.radius_m",
                        detail: format!(
                            "the {name} area is {area:.6e} m² and the reference circle is {circle:.6e} m², but the flat edges of the mesh explain a difference of at most {allowed:.1e} m²"
                        ),
                    });
                }
            }
            reference_section = Some(ReferenceSection {
                declared_area_m2: circle,
                inlet_area_m2: inlet.area,
                outlet_area_m2: outlet.area,
                allowed_inlet_difference_m2: allowed_differences[0],
                allowed_outlet_difference_m2: allowed_differences[1],
            });
            let span = subtract(outlet.centre, inlet.centre);
            let length = norm(span);
            let straight = dot(span, inlet.outward) <= -PLANARITY * length
                && dot(span, outlet.outward) >= PLANARITY * length;
            if !straight || (length / reference.length_m - 1.).abs() > COORDINATE_ROUNDING {
                return Err(CaseError::InconsistentReference {
                    field: "reference.length_m",
                    detail: format!(
                        "the inlet and outlet must face each other {} m apart, and the mesh has {length:.6e} m between them",
                        reference.length_m
                    ),
                });
            }
        }
        Ok(Self {
            mesh: FlowMesh::External(mesh),
            on_median_dual,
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
                convection: "LUST grad(U)",
                pressure_solver: "solver PCG; preconditioner DIC;",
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
            reference_section,
            maximum_speed_m_s: case.reference.map(|_| PEAK_SPEED_FACTOR * velocity),
        })
    }

    pub(crate) fn pressure_origin(&self) -> f64 {
        self.patches
            .iter()
            .find_map(|patch| match patch.role {
                PatchRole::Outlet { kinematic_pressure } => Some(kinematic_pressure),
                _ => None,
            })
            .unwrap_or(0.)
    }

    pub(crate) fn inlet(&self) -> &FlowPatch {
        self.find(|role| matches!(role, PatchRole::Inlet { .. }))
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

fn annular_average(mean_velocity_m_s: f64, radial_cells: u32) -> Vec<[f64; 3]> {
    let n = f64::from(radial_cells);
    (0..radial_cells)
        .map(|i| {
            let inner = f64::from(i) / n;
            let outer = f64::from(i + 1) / n;
            [
                mean_velocity_m_s * (2. - inner * inner - outer * outer),
                0.,
                0.,
            ]
        })
        .collect()
}

#[cfg(test)]
mod pipe_tests {
    #[test]
    fn developed_faces_conserve_the_prescribed_mean() {
        for cells in [4, 12, 24, 96] {
            let speed = super::annular_average(0.02, cells);
            let weighted = speed
                .iter()
                .enumerate()
                .map(|(index, v)| (2. * index as f64 + 1.) * v[0])
                .sum::<f64>()
                / f64::from(cells).powi(2);
            assert!((weighted - 0.02).abs() < 1e-14);
            assert!(speed.windows(2).all(|v| v[0][0] > v[1][0] && v[1][0] > 0.));
        }
    }
}
