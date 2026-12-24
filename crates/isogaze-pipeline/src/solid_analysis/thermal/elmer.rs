use super::super::SolidModel;
use crate::{
    SolveError,
    general::{Analysis, ConditionKind, Target},
    solid::Elements,
    solid_mesh::side_nodes,
};
use isogaze_core::{
    Association,
    formats::{Format, FrdFrame, read_mesh},
};
use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

const SOLVERS: &str = r#"Equation 1
  Active Solvers(2) = 1 2
End

Solver 1
  Equation = Heat Equation
  Procedure = "HeatSolve" "HeatSolver"
  Variable = Temperature
  Calculate Loads = Logical True
  Linear System Solver = Iterative
  Linear System Iterative Method = BiCGStab
  Linear System Max Iterations = 500
  Linear System Convergence Tolerance = 1.0e-12
  Linear System Preconditioning = ILU0
End

Solver 2
  Exec Solver = After Simulation
  Equation = Result Output
  Procedure = "ResultOutputSolve" "ResultOutputSolver"
  Output File Name = "thermal"
  Vtu Format = Logical True
  Binary Output = Logical False
  Save Geometry Ids = Logical False
End
"#;

const SCRIPT: &str = r#"
set -eu
export ELMER_HOME=/input/engine
export LD_LIBRARY_PATH=/input/engine/lib/elmersolver:/input/engine/share/elmersolver/lib
export OMP_NUM_THREADS=1
cp -r /input/case/. /work/
cd /work
TIMEFORMAT="isogaze_compute_seconds %R"
time /input/engine/bin/ElmerSolver
"#;

pub(super) fn write(model: &SolidModel, directory: &Path) -> Result<&'static str, SolveError> {
    let [step] = model.case.steps() else {
        return Err(unsupported("a single steady conduction step is required"));
    };
    if !matches!(step.analysis, Analysis::SteadyHeat) {
        return Err(unsupported("only steady conduction is connected"));
    }
    let (element_type, face_type) = match &model.mesh.elements {
        Elements::Hexahedra(_) => (808, 404),
        Elements::QuadraticTetrahedra(_) => (510, 306),
        Elements::QuadraticHexahedra(_) => {
            return Err(unsupported("use linear hexahedra or quadratic tetrahedra"));
        }
    };
    let cells = &model.mesh.elements;
    let input = directory.join("case");
    let mesh = input.join("mesh");
    fs::create_dir(&input)?;
    fs::create_dir(&mesh)?;
    let mut nodes = String::new();
    for (index, [x, y, z]) in model.mesh.points.iter().enumerate() {
        writeln!(nodes, "{} -1 {x:e} {y:e} {z:e}", index + 1).unwrap();
    }
    fs::write(mesh.join("mesh.nodes"), nodes)?;

    let mut sif = String::from(
        "Header\n  Check Keywords Warn\n  Mesh DB \".\" \"mesh\"\nEnd\n\nSimulation\n  Coordinate System = Cartesian 3D\n  Simulation Type = Steady\n  Steady State Max Iterations = 1\n  Output Intervals = 1\nEnd\n\n",
    );
    sif.push_str(SOLVERS);
    let mut body_ids = vec![0; cells.len()];
    for (index, body) in model.bodies.iter().enumerate() {
        let id = index + 1;
        let thermal = body
            .material
            .thermal
            .as_ref()
            .ok_or_else(|| unsupported("each body needs thermal conductivity"))?;
        writeln!(sif, "\nBody {id}\n  Target Bodies(1) = {id}\n  Equation = 1\n  Material = {id}\nEnd\n\nMaterial {id}\n  Heat Conductivity = Real {:e}\nEnd", thermal.conductivity_w_m_k).unwrap();
        for &element in &body.elements {
            if std::mem::replace(&mut body_ids[element], id) != 0 {
                return Err(unsupported("each element needs exactly one body"));
            }
        }
    }
    if body_ids.contains(&0) {
        return Err(unsupported("each element needs exactly one body"));
    }
    let mut elements = String::new();
    for (index, cell) in cells.iter().enumerate() {
        write!(elements, "{} {} {element_type}", index + 1, body_ids[index]).unwrap();
        for node in cell {
            write!(elements, " {}", node + 1).unwrap();
        }
        elements.push('\n');
    }
    fs::write(mesh.join("mesh.elements"), elements)?;

    let mut boundaries = String::new();
    let mut face_count = 0;
    for (index, condition) in step.conditions.iter().enumerate() {
        let Target::Region(region) = &condition.target else {
            return Err(unsupported("thermal loads in the volume are unavailable"));
        };
        let value = match condition.kind {
            ConditionKind::Temperature { temperature_k } => {
                format!("Temperature = Real {temperature_k:e}")
            }
            ConditionKind::Adiabatic => continue,
            ConditionKind::HeatFlux { heat_flux_w_m2 } => {
                format!("Heat Flux = Real {heat_flux_w_m2:e}")
            }
            _ => {
                return Err(unsupported(
                    "use prescribed wall temperatures, heat flux, or adiabatic walls",
                ));
            }
        };
        let id = index + 1;
        let surface = model.mesh.surface(region)?;
        writeln!(
            sif,
            "\nBoundary Condition {id}\n  Target Boundaries(1) = {id}\n  {value}\nEnd"
        )
        .unwrap();
        for &(element, side) in &surface.sides {
            face_count += 1;
            write!(
                boundaries,
                "{face_count} {id} {} 0 {face_type}",
                element + 1
            )
            .unwrap();
            for node in side_nodes(&model.mesh.elements, element, side) {
                write!(boundaries, " {}", node + 1).unwrap();
            }
            boundaries.push('\n');
        }
    }
    fs::write(mesh.join("mesh.boundary"), boundaries)?;
    fs::write(
        mesh.join("mesh.header"),
        format!(
            "{} {} {face_count}\n2\n{face_type} {face_count}\n{element_type} {}\n",
            model.mesh.points.len(),
            cells.len(),
            cells.len()
        ),
    )?;
    fs::write(input.join("ELMERSOLVER_STARTINFO"), "case.sif\n1\n")?;
    fs::write(input.join("case.sif"), sif)?;
    Ok(SCRIPT)
}

pub(super) fn read(
    model: &SolidModel,
    work: &Path,
    log: &str,
    generation: u64,
) -> Result<(PathBuf, FrdFrame), SolveError> {
    if !finished(log) {
        return Err(SolveError::Failed(
            "Elmer did not finish the thermal solve".into(),
        ));
    }
    let path = work.join("mesh/thermal_t0001.vtu");
    let mut dataset = read_mesh(&path, Format::Vtu, generation)
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    if dataset.points.len() != model.mesh.points.len()
        || dataset
            .points
            .iter()
            .zip(&model.mesh.points)
            .any(|(actual, expected)| {
                actual.iter().zip(expected).any(|(actual, expected)| {
                    (actual - expected).abs() > 2e-6 * expected.abs().max(1e-9)
                })
            })
    {
        return Err(SolveError::Failed(
            "Elmer returned a different nodal mesh".into(),
        ));
    }
    let temperature = dataset
        .fields
        .iter()
        .find(|field| {
            field.association == Association::Point
                && field.name.eq_ignore_ascii_case("temperature")
                && field.components == 1
        })
        .ok_or_else(|| SolveError::Failed("Elmer returned no nodal temperature".into()))?;
    let mut temperature = temperature.clone();
    temperature.name = "NDTEMP".into();
    let mut loads = dataset
        .fields
        .iter()
        .find(|field| {
            field.association == Association::Point
                && field.name.eq_ignore_ascii_case("temperature loads")
                && field.components == 1
        })
        .ok_or_else(|| SolveError::Failed("Elmer returned no nodal temperature reactions".into()))?
        .clone();
    loads.name = "RFL".into();
    dataset.fields = vec![temperature, loads].into();
    Ok((
        path,
        FrdFrame {
            step: 1,
            increment: 1,
            time: 1.,
            dataset: Arc::new(dataset),
        },
    ))
}

fn unsupported(detail: &str) -> SolveError {
    SolveError::Unsupported(format!("Elmer steady conduction: {detail}"))
}

pub(super) fn finished(log: &str) -> bool {
    log.lines()
        .any(|line| line.contains("Elmer Solver: ALL DONE"))
}
