use crate::{
    CaseError, GeneralCase, MeshQuality, Progress, Solution, SolveError,
    connector::{Connector, ConnectorResult},
    general::{Analysis, ConditionKind, Quantity, Target},
    general_evidence::{AnalysisEvidence, GeneralEvidence, OutputValue},
    geometry::{Vector, dot, norm, polygon_area_and_centre, scale, subtract, unit},
    mesh_budget::MeshBudget,
    openfoam::{dictionary, internal_field, vector},
    polymesh::PolyMesh,
    verification::{FLOW_MESH_LIMITS, ResultSources},
};
use isogaze_core::project::{sha256_bytes, sha256_file};
use isogaze_verify::{
    MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_volume_mesh,
        flow::{HEAT_IMBALANCE_LIMIT, RESIDUAL_LIMIT, convergence, heat_balance},
        solver_finished,
    },
};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

const EXPANSION_LIMIT: f64 = 0.1;
const TRANSVERSE_ROUNDOFF: f64 = 64. * f64::EPSILON;
const SCRIPT: &str = r#"
set +e
source /usr/lib/openfoam/openfoam2412/etc/bashrc
set -e
test "${WM_PROJECT_VERSION#v}" = 2412 || exit 78
trap 'find /work -type l -delete' EXIT
cp -Rs /input/. /work/
TIMEFORMAT="isogaze_compute_seconds %R"
time {
    checkMesh -constant
    buoyantBoussinesqSimpleFoam
}
latest=$(foamListTimes -latestTime)
mkdir cell_fields
for field in T U p; do cp "$latest/$field" cell_fields/; done
"#;

#[derive(Debug, Default)]
struct Wall {
    slip: bool,
    temperature: Option<f64>,
}

#[derive(Debug)]
pub(crate) struct NaturalConvection {
    case: GeneralCase,
    mesh: PolyMesh,
    walls: BTreeMap<String, Wall>,
    viscosity: f64,
    prandtl: f64,
    expansion: f64,
    conductivity: Option<f64>,
    reference_temperature: f64,
    gravity: Vector,
    depth_axis: Option<usize>,
    hydrostatic_speed_scale: Option<f64>,
}

impl NaturalConvection {
    pub(crate) fn new(
        case: &GeneralCase,
        source: PolyMesh,
        budget: &mut MeshBudget,
    ) -> Result<Self, SolveError> {
        let mesh = if source.is_tetrahedral() {
            source.median_dual(budget)?
        } else {
            source
        };
        let [body] = case.bodies() else {
            return Err(CaseError::UnsupportedAnalysis(
                "natural convection through several fluid bodies".into(),
            )
            .into());
        };
        let step = &case.steps()[0];
        let Analysis::NaturalConvection {
            gravity_m_s2,
            reference_temperature_k,
        } = step.analysis
        else {
            unreachable!("the natural convection connector needs a natural convection step");
        };
        let material = case.material_of(body);
        let fluid = material
            .fluid
            .expect("a parsed convection case has a fluid");
        let expansion = fluid
            .volume_expansion_per_k
            .expect("convection needs thermal expansion");
        let conductivity = material.thermal.map(|law| law.conductivity_w_m_k);
        let mut walls = BTreeMap::<String, Wall>::new();
        let mut min_temperature = reference_temperature_k;
        let mut max_temperature = reference_temperature_k;
        for condition in &step.conditions {
            let Target::Region(region) = &condition.target else {
                return Err(CaseError::UnsupportedAnalysis(
                    "natural convection body conditions".into(),
                )
                .into());
            };
            let wall = walls.entry(region.to_string()).or_default();
            match condition.kind {
                ConditionKind::NoSlipWall | ConditionKind::Adiabatic => {}
                ConditionKind::SlipWall => wall.slip = true,
                ConditionKind::Temperature { temperature_k } => {
                    wall.temperature = Some(temperature_k);
                    min_temperature = min_temperature.min(temperature_k);
                    max_temperature = max_temperature.max(temperature_k);
                }
                _ => {
                    return Err(CaseError::UnsupportedAnalysis(
                        "natural convection needs isothermal or adiabatic walls".into(),
                    )
                    .into());
                }
            }
        }
        let expansion_ratio = expansion * (max_temperature - min_temperature);
        if expansion_ratio > EXPANSION_LIMIT {
            return Err(CaseError::OutOfRange {
                field: "Boussinesq thermal expansion over the temperature range".into(),
                value: expansion_ratio,
                range: format!("at most {EXPANSION_LIMIT}"),
            }
            .into());
        }
        for output in case.outputs() {
            match &output.quantity {
                Quantity::NusseltNumber { region, .. }
                    if walls.get(region.as_str()).and_then(|wall| wall.temperature).is_some() => {}
                Quantity::HeatFlow { region } if conductivity.is_some() && walls.contains_key(region.as_str()) => {}
                _ => return Err(CaseError::UnsupportedAnalysis(
                    "this natural convection output. Nusselt number needs an isothermal wall and heat flow needs thermal conductivity".into(),
                ).into()),
            }
        }
        let depth_axis = depth_axis(&mesh, &walls, gravity_m_s2);
        let hydrostatic_speed_scale = stable_buoyancy_speed(&mesh, &walls, gravity_m_s2, expansion);
        Ok(Self {
            case: case.clone(),
            mesh,
            walls,
            viscosity: fluid.kinematic_viscosity_m2_s,
            prandtl: fluid
                .prandtl_number
                .expect("convection needs a Prandtl number"),
            expansion,
            conductivity,
            reference_temperature: reference_temperature_k,
            gravity: gravity_m_s2,
            depth_axis,
            hydrostatic_speed_scale,
        })
    }

    fn field(
        &self,
        directory: &Path,
        name: &str,
        dimensions: &str,
        initial: &str,
        patch: impl Fn(&Wall) -> String,
    ) -> Result<(), SolveError> {
        let mut body = format!(
            "dimensions [{dimensions}]; internalField uniform {initial}; boundaryField {{\n"
        );
        for (region, wall) in &self.walls {
            writeln!(body, "{region} {{ {} }}", patch(wall)).expect("writing into a String");
        }
        body.push('}');
        dictionary(
            directory,
            &format!("0/{name}"),
            if name == "U" {
                "volVectorField"
            } else {
                "volScalarField"
            },
            &body,
        )
    }

    fn heat_flux(&self, temperatures: &[f32]) -> Result<BTreeMap<String, (f64, f64)>, SolveError> {
        let centres = self.mesh.cell_centres();
        self.mesh
            .patches
            .iter()
            .map(|patch| {
                let wall = &self.walls[patch.name.as_str()];
                let mut integral = 0.;
                let mut area = 0.;
                for face in patch.faces.clone() {
                    let (area_vector, centre) =
                        polygon_area_and_centre(&self.mesh.face_points(face));
                    let size = norm(area_vector);
                    area += size;
                    if let Some(wall_temperature) = wall.temperature {
                        let (owner, _) = self.mesh.face_cells(face);
                        let distance = dot(
                            subtract(centre, centres[owner]),
                            scale(area_vector, 1. / size),
                        );
                        if !distance.is_finite() || distance <= 0. {
                            return Err(SolveError::Failed(format!(
                                "cannot measure heat flow at a folded face on {}",
                                patch.name
                            )));
                        }
                        integral +=
                            size * (wall_temperature - f64::from(temperatures[owner])) / distance;
                    }
                }
                Ok((patch.name.to_string(), (integral, area)))
            })
            .collect()
    }
}

impl Connector for NaturalConvection {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        for name in ["0", "constant", "system"] {
            fs::create_dir(directory.join(name))?;
        }
        self.mesh
            .write(&directory.join("constant/polyMesh"), |_| "wall")?;
        dictionary(
            directory,
            "constant/transportProperties",
            "dictionary",
            &format!(
                "transportModel Newtonian; nu {:e}; beta {:e}; TRef {:e}; Pr {:e}; Prt 0.85;",
                self.viscosity, self.expansion, self.reference_temperature, self.prandtl,
            ),
        )?;
        dictionary(
            directory,
            "constant/g",
            "uniformDimensionedVectorField",
            &format!(
                "dimensions [0 1 -2 0 0 0 0]; value {};",
                vector(self.gravity),
            ),
        )?;
        dictionary(
            directory,
            "constant/turbulenceProperties",
            "dictionary",
            "simulationType laminar;",
        )?;
        self.field(
            directory,
            "T",
            "0 0 0 1 0 0 0",
            &format!("{:e}", self.reference_temperature),
            |wall| {
                wall.temperature.map_or_else(
                    || "type zeroGradient;".into(),
                    |temperature| format!("type fixedValue; value uniform {temperature:e};"),
                )
            },
        )?;
        self.field(directory, "U", "0 1 -1 0 0 0 0", "(0 0 0)", |wall| {
            if wall.slip {
                "type slip;".into()
            } else {
                "type noSlip;".into()
            }
        })?;
        self.field(directory, "p_rgh", "0 2 -2 0 0 0 0", "0", |_| {
            "type fixedFluxPressure; value uniform 0;".into()
        })?;
        self.field(directory, "alphat", "0 2 -1 0 0 0 0", "0", |_| {
            "type calculated; value uniform 0;".into()
        })?;
        let settings = self.case.engine().open_foam;
        let iterations = settings.map_or(1000, |value| value.iterations);
        dictionary(directory, "system/controlDict", "dictionary", &format!(
            "application buoyantBoussinesqSimpleFoam; startFrom startTime; startTime 0; stopAt endTime; endTime {iterations};
            deltaT 1; writeControl timeStep; writeInterval {iterations}; writeFormat ascii; writePrecision 12; runTimeModifiable false;"
        ))?;
        dictionary(
            directory,
            "system/fvSchemes",
            "dictionary",
            r#"
ddtSchemes { default steadyState; }
gradSchemes { default Gauss linear; }
divSchemes {
    default none;
    div(phi,U) bounded Gauss linearUpwind grad(U);
    div(phi,T) bounded Gauss linearUpwind grad(T);
    div((nuEff*dev2(T(grad(U))))) Gauss linear;
}
laplacianSchemes { default Gauss linear corrected; }
interpolationSchemes { default linear; }
snGradSchemes { default corrected; }
"#,
        )?;
        let pressure_solver = if self.mesh.cell_count() > 8192 {
            "solver GAMG; smoother DICGaussSeidel;"
        } else {
            "solver PCG; preconditioner DIC;"
        };
        dictionary(
            directory,
            "system/fvSolution",
            "dictionary",
            &format!(
                r#"
solvers {{
    p_rgh {{ {pressure_solver} tolerance 1e-10; relTol 0.01; }}
    "(U|T)" {{ solver PBiCGStab; preconditioner DILU; tolerance 1e-10; relTol 0.01; }}
}}
SIMPLE {{ nNonOrthogonalCorrectors {}; pRefCell 0; pRefValue 0; }}
relaxationFactors {{ fields {{ p_rgh {}; }} equations {{ U {}; T 0.7; }} }}
"#,
                settings.map_or(1, |value| value.non_orthogonal_correctors),
                settings.map_or(0.3, |value| value.pressure_relaxation),
                settings.map_or(0.7, |value| value.velocity_relaxation)
            ),
        )?;
        Ok(SCRIPT)
    }

    fn read(
        &self,
        work: &Path,
        _log: &str,
        generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        let mut hashes = String::new();
        let mut read = |name, components| -> Result<Vec<f32>, SolveError> {
            let file = work.join("cell_fields").join(name);
            let text = fs::read_to_string(&file)?;
            hashes.push_str(&sha256_file(file)?);
            let values = internal_field(&text)
                .or_else(|| uniform_field(&text, components, self.mesh.cell_count()))
                .ok_or_else(|| {
                    SolveError::Failed(format!("could not read OpenFOAM field {name}"))
                })?;
            if values.len() != components * self.mesh.cell_count()
                || values.iter().any(|value| !value.is_finite())
            {
                return Err(SolveError::Failed(format!(
                    "OpenFOAM field {name} does not match the solved cells"
                )));
            }
            Ok(values)
        };
        let pressure = read("p", 1)?;
        let velocity = read("U", 3)?;
        let mut peak_velocity_components_m_s = [0_f64; 3];
        for row in velocity.chunks_exact(3) {
            for (peak, value) in peak_velocity_components_m_s.iter_mut().zip(row) {
                *peak = peak.max(f64::from(value.abs()));
            }
        }
        let temperature = read("T", 1)?;
        let flux = self.heat_flux(&temperature)?;
        let outputs = self
            .case
            .outputs()
            .iter()
            .map(|output| {
                let value = match &output.quantity {
                    Quantity::NusseltNumber {
                        region,
                        length_m,
                        temperature_difference_k,
                    } => {
                        let (gradient_integral, area) = flux[region.as_str()];
                        gradient_integral.abs() / area * length_m / temperature_difference_k
                    }
                    Quantity::HeatFlow { region } => {
                        flux[region.as_str()].0 * self.conductivity.expect("checked before writing")
                    }
                    _ => unreachable!("unsupported outputs were refused before solve"),
                };
                (
                    output.name.to_string(),
                    OutputValue {
                        unit: output.quantity.unit().into(),
                        value,
                        relative_accuracy: output.relative_accuracy,
                    },
                )
            })
            .collect();
        let total: f64 = flux.values().map(|entry| entry.0.abs()).sum();
        let heat_imbalance = if total == 0. {
            0.
        } else {
            flux.values().map(|entry| entry.0).sum::<f64>().abs() / (total / 2.)
        };
        Ok(ConnectorResult {
            dataset: self
                .mesh
                .decomposed_dataset(
                    generation,
                    &[
                        ("p", 1, &pressure),
                        ("U", 3, &velocity),
                        ("T", 1, &temperature),
                    ],
                )?
                .into(),
            sources: ResultSources::single(sha256_bytes(hashes.as_bytes())),
            evidence: GeneralEvidence {
                capability: self.case.capability(),
                outputs,
                details: AnalysisEvidence::NaturalConvection {
                    heat_imbalance,
                    peak_velocity_components_m_s,
                },
            },
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::NaturalConvection {
            heat_imbalance,
            peak_velocity_components_m_s,
        } = evidence.details
        else {
            return Err(SolveError::Failed(
                "missing natural convection evidence".into(),
            ));
        };
        let peak = peak_velocity_components_m_s.into_iter().fold(0., f64::max);
        let transverse = self
            .depth_axis
            .filter(|&axis| peak_velocity_components_m_s[axis] <= peak * TRANSVERSE_ROUNDOFF)
            .map(|axis| ["Ux", "Uy", "Uz"][axis]);
        let residuals = ["p_rgh", "Ux", "Uy", "Uz", "T"].map(|equation| {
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
        let convergence = if let Some(scale) = self.hydrostatic_speed_scale {
            let speed = norm(peak_velocity_components_m_s);
            let mut check = convergence(
                "analysis.convection-convergence",
                [
                    ("p_rgh", residuals[0]),
                    ("T", residuals[4]),
                    ("velocity_over_buoyancy_speed", Some(speed / scale)),
                ],
            )?;
            check.version = 2;
            check.method = "Check pressure and temperature residuals and compare the peak velocity in a stably stratified enclosure with the buoyancy speed from the wall temperatures and enclosure height.".into();
            check
        } else {
            convergence(
                "analysis.convection-convergence",
                ["p_rgh", "Ux", "Uy", "Uz", "T"]
                    .into_iter()
                    .zip(residuals)
                    .filter(|&(equation, _)| Some(equation) != transverse),
            )?
        };
        let outputs = self.case.expected_values(&evidence.outputs);
        Ok(vec![
            solver_finished(
                solution.log.lines().any(|line| line.trim() == "End"),
                "OpenFOAM did not finish the natural convection solve.",
            )?,
            finite_volume_mesh(Some(self.mesh.quality()), &FLOW_MESH_LIMITS)?,
            heat_balance(heat_imbalance)?,
            convergence,
            expected_values(&outputs)?,
        ])
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!({"heat_imbalance": HEAT_IMBALANCE_LIMIT, "initial_residual": RESIDUAL_LIMIT, "expansion": EXPANSION_LIMIT, "transverse_roundoff_ratio": TRANSVERSE_ROUNDOFF})
    }

    fn limitations(&self) -> Vec<String> {
        vec!["Steady Boussinesq flow with constant transport properties and isothermal or adiabatic walls. Heat flux uses the wall temperature and adjacent cell centre. For a one-layer extrusion with parallel adiabatic slip faces and tangent gravity, a transverse velocity at round-off scale is exempt from the normalized residual check. In a stably stratified enclosure with parallel isothermal ends and adiabatic sides, peak velocity is scaled by the buoyancy speed from the imposed temperatures.".into()]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        Some(MeshQuality::OpenFoam(self.mesh.quality()))
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        FLOW_MESH_LIMITS.failures(&self.mesh.quality())
    }
}

fn uniform_field(text: &str, components: usize, cells: usize) -> Option<Vec<f32>> {
    let (_, field) = text.split_once("internalField")?;
    let field = field
        .trim_start()
        .strip_prefix("uniform")?
        .split_once(';')?
        .0;
    let tuple = field.trim().trim_start_matches('(').trim_end_matches(')');
    let values = tuple
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<Vec<f32>, _>>()
        .ok()?;
    (values.len() == components).then(|| values.repeat(cells))
}

fn depth_axis(mesh: &PolyMesh, walls: &BTreeMap<String, Wall>, gravity: Vector) -> Option<usize> {
    mesh.one_layer_depth(
        |patch| {
            let wall = &walls[patch.name.as_str()];
            wall.slip && wall.temperature.is_none()
        },
        |axis| gravity[axis] == 0.,
    )
}

fn stable_buoyancy_speed(
    mesh: &PolyMesh,
    walls: &BTreeMap<String, Wall>,
    gravity: Vector,
    expansion: f64,
) -> Option<f64> {
    let down = unit(gravity)?;
    let (top, bottom) = mesh.points().iter().map(|&point| dot(point, down)).fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(top, bottom), value| (top.min(value), bottom.max(value)),
    );
    let height = bottom - top;
    let plane_tolerance = height * 1e-10;
    let mut top_temperature: Option<f64> = None;
    let mut bottom_temperature: Option<f64> = None;
    for patch in &mesh.patches {
        let temperature = walls.get(patch.name.as_str())?.temperature;
        for face in patch.faces.clone() {
            let points = mesh.face_points(face);
            let on_plane = |plane: f64| {
                points
                    .iter()
                    .all(|&point| (dot(point, down) - plane).abs() <= plane_tolerance)
            };
            let stored = if on_plane(top) {
                &mut top_temperature
            } else if on_plane(bottom) {
                &mut bottom_temperature
            } else {
                let normal = unit(polygon_area_and_centre(&points).0)?;
                if temperature.is_some() || dot(normal, down).abs() > 1e-10 {
                    return None;
                }
                continue;
            };
            let temperature = temperature?;
            if stored.is_some_and(|other| other != temperature) {
                return None;
            }
            *stored = Some(temperature);
        }
    }
    let difference = top_temperature? - bottom_temperature?;
    let speed = (norm(gravity) * expansion * difference * height).sqrt();
    (speed > 0. && speed.is_finite()).then_some(speed)
}
