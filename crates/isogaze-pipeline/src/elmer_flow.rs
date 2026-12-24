use crate::{
    FlowCase, FlowCondition, InletProfile, Patch, SolveError, SolvedDataset,
    geometry::{Vector, add, cross, dot, norm, polygon_area_and_centre, scale, subtract, unit},
    polymesh::PolyMesh,
};
use isogaze_core::{
    Association,
    formats::{Format, read_mesh},
    project::sha256_file,
};
use std::{collections::BTreeSet, fmt::Write, fs, path::Path};

const SCRIPT: &str = r#"
set -eu
export ELMER_HOME=/engine
export LD_LIBRARY_PATH=/engine/lib/elmersolver:/engine/share/elmersolver/lib
export OMP_NUM_THREADS=1
cp -r /input/case/. /work/
cd /work
TIMEFORMAT="isogaze_compute_seconds %R"
time /engine/bin/ElmerSolver
"#;

const SOLVERS: &str = r#"
Solver 1
  Equation = Navier-Stokes
  Procedure = "FlowSolve" "FlowSolver"
  Variable = Flow Solution[Velocity:3 Pressure:1]
  Stabilization Method = Stabilized
  Steady State Convergence Tolerance = 1.0e-10
  Nonlinear System Convergence Tolerance = 1.0e-10
  Nonlinear System Max Iterations = 60
  Nonlinear System Newton After Iterations = 4
  Linear System Solver = Iterative
  Linear System Iterative Method = BiCGStab
  Linear System Max Iterations = 500
  Linear System Convergence Tolerance = 1.0e-12
  Linear System Preconditioning = ILU1
  Linear System Abort Not Converged = True
End

Solver 2
  Exec Solver = After Simulation
  Equation = Result Output
  Procedure = "ResultOutputSolve" "ResultOutputSolver"
  Output File Name = "flow"
  Vtu Format = Logical True
  Binary Output = Logical False
  Save Geometry Ids = Logical False
End
"#;

pub(crate) struct FlowResult {
    pub(crate) dataset: SolvedDataset,
    pub(crate) patches: Vec<Patch>,
    pub(crate) digest: String,
    pub(crate) residual: f64,
}

fn developed_inlet(
    mesh: &PolyMesh,
    patch: std::ops::Range<usize>,
    mean_speed: f64,
) -> Result<std::collections::BTreeMap<usize, f64>, SolveError> {
    let faces: Vec<_> = patch
        .map(|face| (mesh.face_corners(face).to_vec(), mesh.face_points(face)))
        .collect();
    let mut speeds = crate::section::MeshedSection::new(&faces)
        .nodal_shape(&crate::mesh_budget::MeshBudget::new(&Default::default()))?
        .ok_or_else(|| unsupported("the inlet profile failed to converge"))?;
    let mut area = 0.;
    let mut integral = 0.;
    for (nodes, points) in &faces {
        let size = norm(polygon_area_and_centre(points).0);
        area += size;
        integral += size * nodes.iter().map(|node| speeds[node]).sum::<f64>() / nodes.len() as f64;
    }
    if !integral.is_finite() || integral <= 0. {
        return Err(unsupported("the inlet needs at least one interior node"));
    }
    for speed in speeds.values_mut() {
        *speed *= mean_speed * area / integral;
    }
    Ok(speeds)
}

pub(crate) fn write(
    case: &FlowCase,
    mesh: &PolyMesh,
    directory: &Path,
) -> Result<&'static str, SolveError> {
    if !mesh.is_tetrahedral() {
        return Err(unsupported("the fluid mesh needs linear tetrahedra"));
    }
    let inlet = case
        .boundaries
        .iter()
        .filter(|boundary| matches!(boundary.condition, FlowCondition::VelocityInlet { .. }))
        .count();
    let outlet = case
        .boundaries
        .iter()
        .filter(|boundary| matches!(boundary.condition, FlowCondition::PressureOutlet { .. }))
        .count();
    if inlet != 1 || outlet != 1 {
        return Err(unsupported(
            "use one velocity inlet and one pressure outlet",
        ));
    }
    let inlet_patch = case
        .boundaries
        .iter()
        .find(|boundary| matches!(boundary.condition, FlowCondition::VelocityInlet { .. }))
        .expect("the inlet is present");
    let direction = patch_normal(mesh, &inlet_patch.region)?;
    let input = directory.join("case");
    let files = input.join("mesh");
    fs::create_dir(&input)?;
    fs::create_dir(&files)?;
    let mut nodes = String::new();
    for (index, [x, y, z]) in mesh.points().iter().enumerate() {
        writeln!(nodes, "{} -1 {x:e} {y:e} {z:e}", index + 1).unwrap();
    }
    fs::write(files.join("mesh.nodes"), nodes)?;
    let mut cells = vec![BTreeSet::new(); mesh.cell_count()];
    for (face, nodes) in mesh.faces().iter().enumerate() {
        let (owner, neighbour) = mesh.face_cells(face);
        cells[owner].extend(nodes.iter().copied());
        if let Some(neighbour) = neighbour {
            cells[neighbour].extend(nodes.iter().copied());
        }
    }
    let mut elements = String::new();
    for (index, cell) in cells.into_iter().enumerate() {
        let mut nodes: [usize; 4] = cell
            .into_iter()
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| unsupported("each cell needs four distinct nodes"))?;
        let [a, b, c, d] = nodes.map(|node| mesh.points()[node]);
        if dot(cross(subtract(b, a), subtract(c, a)), subtract(d, a)) < 0. {
            nodes.swap(2, 3);
        }
        writeln!(
            elements,
            "{} 1 504 {} {} {} {}",
            index + 1,
            nodes[0] + 1,
            nodes[1] + 1,
            nodes[2] + 1,
            nodes[3] + 1
        )
        .unwrap();
    }
    fs::write(files.join("mesh.elements"), elements)?;
    let mut boundaries = String::new();
    let mut boundary_count = 0;
    let mut point_count = 0;
    let mut sif = format!(
        "Header\n  Check Keywords Warn\n  Mesh DB \".\" \"mesh\"\nEnd\n\nSimulation\n  Coordinate System = Cartesian 3D\n  Simulation Type = Steady\n  Steady State Max Iterations = 1\n  Output Intervals = 1\n  Max Output Level = 5\nEnd\n\nBody 1\n  Target Bodies(1) = 1\n  Equation = 1\n  Material = 1\nEnd\n\nMaterial 1\n  Density = Real {:e}\n  Viscosity = Real {:e}\nEnd\n\nEquation 1\n  Active Solvers(2) = 1 2\nEnd\n",
        case.fluid.density_kg_m3,
        case.fluid.density_kg_m3 * case.fluid.kinematic_viscosity_m2_s
    );
    sif.push_str(SOLVERS);
    let mut ordered_boundaries = case.boundaries.iter().collect::<Vec<_>>();
    ordered_boundaries
        .sort_by_key(|boundary| matches!(boundary.condition, FlowCondition::VelocityInlet { .. }));
    for (index, boundary) in ordered_boundaries.into_iter().enumerate() {
        let id = index + 1;
        let patch = mesh
            .patch(&boundary.region)
            .ok_or_else(|| unsupported("a boundary region is missing"))?;
        let condition = match boundary.condition {
            FlowCondition::VelocityInlet {
                mean_velocity_m_s,
                profile: InletProfile::Uniform,
            } => {
                let [u, v, w] = scale(direction, -mean_velocity_m_s);
                format!(
                    "Velocity 1 = Real {u:e}\n  Velocity 2 = Real {v:e}\n  Velocity 3 = Real {w:e}"
                )
            }
            FlowCondition::VelocityInlet {
                mean_velocity_m_s,
                profile: InletProfile::FullyDeveloped,
            } => {
                let speeds = developed_inlet(mesh, patch.faces.clone(), mean_velocity_m_s)?;
                for (node, speed) in speeds {
                    point_count += 1;
                    let bc = case.boundaries.len() + point_count;
                    let [u, v, w] = scale(direction, -speed);
                    writeln!(sif,"\nBoundary Condition {bc}\n  Target Boundaries(1) = {bc}\n  Velocity 1 = Real {u:e}\n  Velocity 2 = Real {v:e}\n  Velocity 3 = Real {w:e}\nEnd").unwrap();
                    boundary_count += 1;
                    writeln!(boundaries, "{boundary_count} {bc} 0 0 101 {}", node + 1).unwrap();
                }
                String::new()
            }
            FlowCondition::PressureOutlet { gauge_pressure_pa } => {
                let normal = patch_normal(mesh, &boundary.region)?;
                if dot(direction, normal) > -0.999999 {
                    return Err(unsupported("the pressure outlet must oppose the inlet"));
                }
                let mut traction = format!("Normal Force = Real {:e}", -gauge_pressure_pa);
                if matches!(
                    inlet_patch.condition,
                    FlowCondition::VelocityInlet {
                        profile: InletProfile::FullyDeveloped,
                        ..
                    }
                ) {
                    let axis = normal
                        .iter()
                        .position(|x| x.abs() > 0.999999)
                        .ok_or_else(|| {
                            unsupported("the developed outlet needs an axis-aligned plane")
                        })?;
                    for component in 0..3 {
                        if component != axis {
                            write!(traction, "\n  Velocity {} = Real 0", component + 1).unwrap();
                        }
                    }
                }
                traction
            }
            FlowCondition::NoSlipWall => {
                "Velocity 1 = Real 0\n  Velocity 2 = Real 0\n  Velocity 3 = Real 0".into()
            }
            FlowCondition::MovingWall { velocity_m_s } => {
                let normal = patch_normal(mesh, &boundary.region)?;
                if dot(velocity_m_s, normal).abs() > 1e-10 * norm(velocity_m_s) {
                    return Err(unsupported("wall motion needs to be tangential"));
                }
                let [u, v, w] = velocity_m_s;
                format!(
                    "Velocity 1 = Real {u:e}\n  Velocity 2 = Real {v:e}\n  Velocity 3 = Real {w:e}"
                )
            }
            FlowCondition::SlipWall => {
                let normal = patch_normal(mesh, &boundary.region)?;
                let axis = normal.iter().position(|value| value.abs() >= 0.999999)
                    .filter(|_| dot(normal, direction).abs() < 1e-10)
                    .ok_or_else(|| unsupported("a slip wall must be an axis-aligned plane parallel to the inlet velocity"))?;
                format!("Velocity {} = Real 0", axis + 1)
            }
            _ => {
                return Err(unsupported(
                    "use a uniform or developed inlet and stationary or translating walls",
                ));
            }
        };
        writeln!(
            sif,
            "\nBoundary Condition {id}\n  Target Boundaries(1) = {id}\n  {condition}\nEnd"
        )
        .unwrap();
        for face in patch.faces.clone() {
            boundary_count += 1;
            let [a, b, c] = <[usize; 3]>::try_from(mesh.face_corners(face))
                .map_err(|_| unsupported("a boundary face is not triangular"))?;
            let (element, _) = mesh.face_cells(face);
            writeln!(
                boundaries,
                "{boundary_count} {id} {} 0 303 {} {} {}",
                element + 1,
                a + 1,
                b + 1,
                c + 1
            )
            .unwrap();
        }
    }
    let kinds = if point_count == 0 {
        "2".to_string()
    } else {
        format!("3\n101 {point_count}")
    };
    let triangles = boundary_count - point_count;
    fs::write(files.join("mesh.boundary"), boundaries)?;
    fs::write(
        files.join("mesh.header"),
        format!(
            "{} {} {boundary_count}\n{kinds}\n303 {triangles}\n504 {}\n",
            mesh.points().len(),
            mesh.cell_count(),
            mesh.cell_count()
        ),
    )?;
    fs::write(input.join("ELMERSOLVER_STARTINFO"), "case.sif\n1\n")?;
    fs::write(input.join("case.sif"), sif)?;
    Ok(SCRIPT)
}

pub(crate) fn read(
    mesh: &PolyMesh,
    work: &Path,
    log: &str,
    generation: u64,
) -> Result<FlowResult, SolveError> {
    if !finished(log) {
        return Err(SolveError::Failed(
            "Elmer did not finish the fluid solve".into(),
        ));
    }
    let residual = log
        .lines()
        .rev()
        .find_map(|line| {
            let (_, value) = line.split_once("Relative Change :")?;
            let value = value.trim().parse::<f64>().ok()?;
            (value.is_finite() && value >= 0.).then_some(value)
        })
        .ok_or_else(|| SolveError::Failed("Elmer reported no flow residual".into()))?;
    let path = work.join("mesh/flow_t0001.vtu");
    let dataset = read_mesh(&path, Format::Vtu, generation)
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    if dataset.points.len() != mesh.points().len()
        || dataset
            .points
            .iter()
            .zip(mesh.points())
            .any(|(&a, &b)| norm(subtract(a, b)) > 2e-6 * norm(b).max(1e-9))
    {
        return Err(SolveError::Failed(
            "Elmer returned a different nodal fluid mesh".into(),
        ));
    }
    let find = |name: &str, components| {
        dataset
            .fields
            .iter()
            .find(|field| {
                field.association == Association::Point
                    && field.components == components
                    && field.name.eq_ignore_ascii_case(name)
            })
            .ok_or_else(|| SolveError::Failed(format!("Elmer returned no nodal {name}")))
    };
    let pressure = find("pressure", 1)?;
    let velocity = find("velocity", 3)?;
    let mut patches = Vec::with_capacity(mesh.patches.len());
    for patch in &mesh.patches {
        let mut area_m2 = 0.;
        let mut integrated_pressure = 0.;
        let mut flux = 0.;
        for face in patch.faces.clone() {
            let (area, _) = polygon_area_and_centre(&mesh.face_points(face));
            let size = norm(area);
            let corners = mesh.face_corners(face);
            let inverse = 1. / corners.len() as f64;
            let p: f64 = corners
                .iter()
                .map(|&node| pressure.values.value_f64(node).unwrap_or(f64::NAN))
                .sum();
            let u = corners.iter().fold([0.; 3], |sum, &node| {
                add(
                    sum,
                    std::array::from_fn(|axis| {
                        velocity
                            .values
                            .value_f64(node * 3 + axis)
                            .unwrap_or(f64::NAN)
                    }),
                )
            });
            area_m2 += size;
            integrated_pressure += size * p * inverse;
            flux += dot(area, u) * inverse;
        }
        if !integrated_pressure.is_finite() || !flux.is_finite() || area_m2 <= 0. {
            return Err(SolveError::Failed(format!(
                "Elmer returned invalid patch data for {}",
                patch.name
            )));
        }
        patches.push(Patch {
            name: patch.name.to_string(),
            faces: patch.faces.len() as u64,
            area_m2,
            mean_pressure_pa: Some(integrated_pressure / area_m2),
            outward_flow_m3_s: Some(flux),
        });
    }
    Ok(FlowResult {
        dataset: dataset.into(),
        patches,
        digest: sha256_file(path)?,
        residual,
    })
}

pub(crate) fn finished(log: &str) -> bool {
    log.lines()
        .any(|line| line.contains("Elmer Solver: ALL DONE"))
}

fn patch_normal(mesh: &PolyMesh, region: &crate::RegionName) -> Result<Vector, SolveError> {
    let patch = mesh
        .patch(region)
        .ok_or_else(|| unsupported("a boundary region is missing"))?;
    let mut total = [0.; 3];
    let mut size = 0.;
    for face in patch.faces.clone() {
        let (area, _) = polygon_area_and_centre(&mesh.face_points(face));
        total = add(total, area);
        size += norm(area);
    }
    unit(total)
        .filter(|_| norm(total) >= size * (1. - 1e-8))
        .ok_or_else(|| unsupported("an opening or slip wall must be flat"))
}

fn unsupported(detail: &str) -> SolveError {
    SolveError::Unsupported(format!("Elmer laminar flow: {detail}"))
}
