use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError,
    connector::{Connector, ConnectorResult},
    general::{Analysis, ConditionKind, Quantity, Target},
    general_evidence::{AnalysisEvidence, GeneralEvidence, OutputValue},
    geometry::{Vector, dot, norm, polygon_area_and_centre, scale, subtract, unit},
    mesh_budget::MeshBudget,
    openfoam::{dictionary, internal_field, vector},
    openfoam_velocity_check,
    polymesh::PolyMesh,
    verification::{FLOW_MESH_LIMITS, ResultSources},
};
use isogaze_core::project::{sha256_bytes, sha256_file};
use isogaze_verify::{
    MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_volume_mesh,
        flow::{HEAT_IMBALANCE_LIMIT, RESIDUAL_LIMIT, heat_balance},
        solver_finished,
    },
};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

const EXPANSION_LIMIT: f64 = 0.1;
const SCRIPT: &str = r#"
set +e
source /usr/lib/openfoam/openfoam2412/etc/bashrc
set -e
if test -d /engine; then
    export PATH="/engine/bin:$PATH"
    export LD_LIBRARY_PATH="/engine/lib:$LD_LIBRARY_PATH"
    export FOAM_ETC=/engine/etc
    test -x /engine/bin/checkMesh
fi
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
    velocity_scale_m_s: f64,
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
                Quantity::HeatFlow { region, .. } if conductivity.is_some() && walls.contains_key(region.as_str()) => {}
                _ => return Err(CaseError::UnsupportedAnalysis(
                    "this natural convection output. Nusselt number needs an isothermal wall and heat flow needs thermal conductivity".into(),
                ).into()),
            }
        }
        let down = unit(gravity_m_s2).expect("gravity is nonzero");
        let (top, bottom) = mesh.points().iter().map(|&point| dot(point, down)).fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(top, bottom), point| (top.min(point), bottom.max(point)),
        );
        let height = bottom - top;
        let buoyant_speed = (norm(gravity_m_s2) * expansion_ratio * height).sqrt();
        let velocity_scale_m_s = buoyant_speed.max(fluid.kinematic_viscosity_m2_s / height);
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
            velocity_scale_m_s,
        })
    }

    fn thermal_resolution(&self, evidence: &GeneralEvidence) -> isogaze_verify::Conditions {
        let mut conditions = self.conditions();
        let Some(rayleigh) = conditions.parameters.get("rayleigh_number") else {
            return conditions;
        };
        let nusselt = self
            .case
            .outputs()
            .iter()
            .filter(|output| matches!(output.quantity, Quantity::NusseltNumber { .. }))
            .filter_map(|output| evidence.outputs.get(&output.name.to_string()))
            .map(|output| output.value.abs())
            .reduce(f64::max);
        let factor = match nusselt {
            Some(nu) => (1.3 + 2.4 * (nu.powi(2) - 1.).max(0.)).sqrt(),
            None => 10.4_f64.sqrt() * (rayleigh.value / 1e4).max(1.).powf(0.25),
        };
        if let Some(cells) = conditions.parameters.get_mut("effective_wall_cells") {
            cells.value /= factor;
        }
        conditions
    }

    fn thermal_outputs(
        &self,
        flux: &BTreeMap<String, (f64, f64)>,
    ) -> BTreeMap<String, OutputValue> {
        self.case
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
                    Quantity::HeatFlow { region, .. } => {
                        let (integral, area) = flux[region.as_str()];
                        output.quantity.heat_flow_value(
                            integral * self.conductivity.expect("checked before writing"),
                            area,
                        )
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
            .collect()
    }

    fn iterations(&self) -> u32 {
        self.case
            .engine()
            .open_foam
            .map_or(1000, |settings| settings.iterations)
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

    fn heat_flux(&self, temperatures: &[f64]) -> Result<BTreeMap<String, (f64, f64)>, SolveError> {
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
                        integral += size
                            * (wall_temperature - self.reference_temperature - temperatures[owner])
                            / distance;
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
                self.viscosity, self.expansion, 0., self.prandtl,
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
        self.field(directory, "T", "0 0 0 1 0 0 0", "0", |wall| {
            wall.temperature.map_or_else(
                || "type zeroGradient;".into(),
                |temperature| {
                    format!(
                        "type fixedValue; value uniform {:e};",
                        temperature - self.reference_temperature
                    )
                },
            )
        })?;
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
        let iterations = self.iterations();
        let convergence = openfoam_velocity_check::function(iterations)
            + &crate::flow_settling::temperature_writes(iterations);
        dictionary(directory, "system/controlDict", "dictionary", &format!(
            "application buoyantBoussinesqSimpleFoam; startFrom startTime; startTime 0; stopAt endTime; endTime {iterations};
            deltaT 1; writeControl timeStep; writeInterval {iterations}; writeFormat ascii; writePrecision 12; runTimeModifiable false; functions {{ {convergence} }}"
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
        let mut read = |name, components| -> Result<Vec<f64>, SolveError> {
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
        let pressure: Vec<f32> = read("p", 1)?.into_iter().map(|p| p as f32).collect();
        let velocity = read("U", 3)?;
        let mut peak_velocity_components_m_s = [0_f64; 3];
        for row in velocity.chunks_exact(3) {
            for (peak, value) in peak_velocity_components_m_s.iter_mut().zip(row) {
                *peak = peak.max(value.abs());
            }
        }
        let velocity: Vec<f32> = velocity.into_iter().map(|u| u as f32).collect();
        let temperature = read("T", 1)?;
        let flux = self.heat_flux(&temperature)?;
        let outputs = self.thermal_outputs(&flux);
        let mut output_history = BTreeMap::<String, Vec<f64>>::new();
        for time in crate::flow_settling::samples(self.iterations()) {
            let file = work.join(time.to_string()).join("T");
            let text = fs::read_to_string(&file)?;
            let values = internal_field(&text)
                .or_else(|| uniform_field(&text, 1, self.mesh.cell_count()))
                .filter(|v| v.len() == self.mesh.cell_count() && v.iter().all(|t| t.is_finite()))
                .ok_or_else(|| {
                    SolveError::Failed(format!("invalid cavity temperature at iteration {time}"))
                })?;
            hashes.push_str(&sha256_file(file)?);
            for (name, output) in self.thermal_outputs(&self.heat_flux(&values)?) {
                output_history.entry(name).or_default().push(output.value);
            }
        }
        for (name, output) in &outputs {
            output_history
                .entry(name.clone())
                .or_default()
                .push(output.value);
        }
        let temperature: Vec<f32> = temperature
            .into_iter()
            .map(|value| (self.reference_temperature + value) as f32)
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
            sources: ResultSources::single(sha256_bytes(hashes.as_bytes()))
                .with_previous_velocity(work, self.iterations())?,
            evidence: GeneralEvidence {
                capability: self.case.capability(),
                outputs,
                details: AnalysisEvidence::NaturalConvection {
                    heat_imbalance,
                    output_history,
                    peak_velocity_components_m_s,
                    velocity_change: openfoam_velocity_check::sample(
                        work,
                        self.iterations(),
                        self.mesh.cell_count(),
                    )?,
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
            ref output_history,
            velocity_change,
            ..
        } = evidence.details
        else {
            return Err(SolveError::Failed(
                "missing natural convection evidence".into(),
            ));
        };
        let convergence = openfoam_velocity_check::check(
            "analysis.convection-convergence",
            solution,
            self.iterations(),
            &["p_rgh", "T"],
            velocity_change,
            self.velocity_scale_m_s,
        )?;
        let outputs = self.case.expected_values(&evidence.outputs);
        Ok(vec![
            solver_finished(
                solution.log.lines().any(|line| line.trim() == "End"),
                "OpenFOAM did not finish the natural convection solve.",
            )?,
            finite_volume_mesh(Some(self.mesh.quality()), &FLOW_MESH_LIMITS)?,
            heat_balance(heat_imbalance)?,
            convergence,
            crate::flow_settling::check(output_history, self.case.outputs(), &[])?,
            crate::flow_range::resolution_check(
                self.thermal_resolution(evidence),
                self.case
                    .outputs()
                    .iter()
                    .map(|output| output.relative_accuracy)
                    .fold(1., f64::min),
            )?,
            expected_values(&outputs)?,
        ])
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!({"heat_imbalance": HEAT_IMBALANCE_LIMIT, "initial_residual": RESIDUAL_LIMIT, "expansion": EXPANSION_LIMIT})
    }

    fn limitations(&self) -> Vec<String> {
        vec!["Steady Boussinesq flow with constant transport properties and isothermal or adiabatic walls. Heat flux uses the wall temperature and adjacent cell centre. Velocity convergence uses the buoyancy speed or viscous velocity scale, whichever is larger.".into()]
    }

    fn conditions(&self) -> isogaze_verify::Conditions {
        use crate::flow_range::{Enclosure, range, separate};
        let mesh = &self.mesh;
        let unsupported = || {
            separate(
                "the cavity range needs opposing uniform temperatures, insulated sides and one layer with slip depth faces",
            )
        };
        let Some(bounds) = Enclosure::of(mesh) else {
            return unsupported();
        };
        let mut plates = BTreeMap::new();
        let mut slip_planes = [false; 6];
        for patch in &mesh.patches {
            let wall = &self.walls[patch.name.as_str()];
            for face in patch.faces.clone() {
                let Some((axis, side)) = bounds.plane(mesh, face) else {
                    return unsupported();
                };
                if let Some(temperature) = wall.temperature {
                    if wall.slip
                        || plates
                            .insert((axis, side), temperature)
                            .is_some_and(|old| old != temperature)
                    {
                        return unsupported();
                    }
                } else if wall.slip {
                    slip_planes[2 * axis + side] = true;
                }
            }
        }
        let Some((&(axis, 0), &low)) = plates.first_key_value() else {
            return unsupported();
        };
        let Some(&high) = plates.get(&(axis, 1)) else {
            return unsupported();
        };
        let Some(depth) = (0..3).find(|&direction| {
            direction != axis
                && self.gravity[direction] == 0.
                && bounds.one_layer(mesh, direction)
                && slip_planes[2 * direction]
                && slip_planes[2 * direction + 1]
        }) else {
            return unsupported();
        };
        if plates.len() != 2
            || low == high
            || slip_planes.iter().filter(|&&value| value).count() != 2
        {
            return unsupported();
        }
        let separation = bounds.span(axis);
        let gravity = norm(self.gravity);
        let rayleigh =
            gravity * self.expansion * (high - low).abs() * separation.powi(3) * self.prandtl
                / self.viscosity.powi(2);
        crate::flow_range::resolved(
            range(
                "two-dimensional enclosure with opposing isothermal walls and insulated sides",
                [
                    ("rayleigh_number", rayleigh),
                    ("prandtl_number", self.prandtl),
                    (
                        "transverse_to_thermal_span",
                        bounds.span(3 - axis - depth) / separation,
                    ),
                    (
                        "hot_to_cold_gravity_cosine",
                        (low - high).signum() * self.gravity[axis] / gravity,
                    ),
                ],
            ),
            bounds.wall_cells(mesh, axis),
        )
    }

    fn reached(&self, evidence: &GeneralEvidence) -> BTreeMap<String, isogaze_verify::Parameter> {
        let mut parameters = self.thermal_resolution(evidence).parameters;
        parameters.retain(|key, _| key == "effective_wall_cells");
        parameters
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        Some(MeshQuality::OpenFoam(self.mesh.quality()))
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        FLOW_MESH_LIMITS.failures(&self.mesh.quality())
    }
}

fn uniform_field(text: &str, components: usize, cells: usize) -> Option<Vec<f64>> {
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
        .collect::<Result<Vec<f64>, _>>()
        .ok()?;
    (values.len() == components).then(|| values.repeat(cells))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_a_small_first_cell_temperature_drop_before_wall_integration() {
        for field in [
            "internalField nonuniform List<scalar> 1 ( 299.999937 );",
            "internalField uniform 299.999937;",
        ] {
            let values = internal_field(field)
                .or_else(|| uniform_field(field, 1, 1))
                .unwrap();
            let drop_k = 300. - values[0];
            assert!((drop_k - 0.000063).abs() < 1e-11, "{drop_k}");
        }
    }
}
