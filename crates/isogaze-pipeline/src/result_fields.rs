use crate::{CaseDocument, DISK_BYTES, Evidence, Physics, Problem, SolveError, SolvedDataset};
use isogaze_core::{Association, Dataset, Field, NumericBuffer};
use serde::Deserialize;
use std::{fs::File, io::Read, path::Path};

const SOURCE_GENERATION: u64 = 1;
const START_BYTES: u64 = 512;
const START: &str = "\"provenance\":{\"solver\":";

#[derive(Deserialize)]
struct StoredResult {
    provenance: StoredProvenance,
    dataset: SolvedDataset,
    evidence: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct StoredProvenance {
    case: CaseDocument,
    mesh_sha256: Option<String>,
}

pub fn is_solver_result(path: &Path) -> bool {
    let mut start = Vec::new();
    File::open(path)
        .and_then(|file| file.take(START_BYTES).read_to_end(&mut start))
        .is_ok()
        && String::from_utf8_lossy(&start)
            .split_whitespace()
            .collect::<String>()
            .contains(START)
}

pub fn read_solver_result(path: &Path) -> Result<Dataset, SolveError> {
    read_solver_result_cancellable(path, &isogaze_core::graph::CancellationToken::default())
}

pub fn read_solver_result_cancellable(
    path: &Path,
    cancellation: &isogaze_core::graph::CancellationToken,
) -> Result<Dataset, SolveError> {
    read_solver_view(path, cancellation).map(|view| view.dataset)
}

pub struct SolverView {
    pub dataset: Dataset,
    pub boundary_flow: Option<isogaze_core::flow::BoundaryFlow>,
    pub requested: Option<crate::GeneralEvidence>,
}

pub fn read_solver_view(
    path: &Path,
    cancellation: &isogaze_core::graph::CancellationToken,
) -> Result<SolverView, SolveError> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(DISK_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > DISK_BYTES {
        return Err(SolveError::Budget(format!(
            "a solver result may have {} MiB",
            DISK_BYTES >> 20
        )));
    }
    let stored: StoredResult = serde_json::from_slice(&bytes)
        .map_err(|error| SolveError::Failed(format!("the solver result is unreadable: {error}")))?;
    let mut fields = match flow_density(&stored.provenance.case) {
        Some(density) => flow_fields(&stored.dataset, density)?,
        None => solid_fields(&stored.dataset)?,
    };
    let solved: &Dataset = &stored.dataset;
    if flow_density(&stored.provenance.case).is_some() {
        fields.extend(
            solved
                .fields
                .iter()
                .filter(|field| {
                    field.association == Association::Point && field.name.starts_with("flow_inlet:")
                })
                .cloned(),
        );
    }
    if matches!(&stored.provenance.case, CaseDocument::Structured(case) if matches!(case.physics, Physics::Pipe { .. }))
        && isogaze_core::flow::inlet_label(solved).is_none()
        && let Some([[lo, hi], ..]) = solved.bounds()
        && lo == 0.0
        && hi > 0.0
    {
        let points: Vec<_> = solved
            .points
            .iter()
            .enumerate()
            .filter_map(|(i, point)| (point[0].abs() <= hi * 1e-12).then_some(i))
            .collect();
        fields.extend(isogaze_core::flow::inlet_point_mask(
            "inlet",
            solved.points.len(),
            &points,
        ));
    }
    if isogaze_core::flow::inlet_label(solved).is_none() {
        fields.extend(staged_inlet(
            path,
            &stored.provenance,
            solved,
            bytes.len() as u64,
            cancellation,
        ));
    }
    let dataset = Dataset::new(
        SOURCE_GENERATION,
        solved.points.to_vec(),
        solved.cells.clone(),
        fields,
    )
    .map_err(|error| SolveError::Failed(error.to_string()))?;
    let evidence = stored
        .evidence
        .and_then(|evidence| serde_json::from_value::<Evidence>(evidence).ok());
    let boundary_flow = evidence
        .as_ref()
        .and_then(|evidence| crate::boundary_flow::for_result(&stored.provenance.case, evidence));
    let requested = match evidence {
        Some(Evidence::General(evidence)) => Some(evidence),
        _ => None,
    };
    Ok(SolverView {
        dataset,
        boundary_flow,
        requested,
    })
}

fn staged_inlet(
    solution_path: &Path,
    provenance: &StoredProvenance,
    solved: &Dataset,
    result_bytes: u64,
    cancellation: &isogaze_core::graph::CancellationToken,
) -> Option<Field> {
    use crate::{
        FlowCondition,
        mesh_budget::MeshBudget,
        polymesh::{FILES, PolyMesh},
    };

    let CaseDocument::External(case) = &provenance.case else {
        return None;
    };
    let Problem::LaminarPipeFlow(flow) = case.problem() else {
        return None;
    };
    let inlet = flow
        .boundaries
        .iter()
        .find(|boundary| matches!(boundary.condition, FlowCondition::VelocityInlet { .. }))?;
    let expected = provenance.mesh_sha256.as_deref()?;
    let path = solution_path.canonicalize().ok()?;
    let solve = path.parent()?;
    let root = solve.parent()?;
    if path.file_name()?.to_str()? != crate::pipeline::SOLUTION
        || solve.file_name()?.to_str()? != crate::StageName::Solve.directory_name()
        || !root.file_name()?.to_str()?.ends_with(".stages")
    {
        return None;
    }
    let directory = root
        .join("mesh/export/constant/polyMesh")
        .canonicalize()
        .ok()?;
    if !directory.starts_with(root) {
        return None;
    }
    let mut total = 0_u64;
    for name in FILES {
        let file = directory.join(name).canonicalize().ok()?;
        if file.parent()? != directory {
            return None;
        }
        total = total.checked_add(file.metadata().ok()?.len())?;
    }
    if total > result_bytes.min(DISK_BYTES) || cancellation.is_cancelled() {
        return None;
    }
    let mut budget = MeshBudget::new(cancellation);
    let mesh = PolyMesh::read(&directory, &mut budget).ok()?;
    if mesh.sha256 != expected {
        return None;
    }
    let points = crate::openfoam::inlet_vertices(&mesh, mesh.patch(&inlet.region)?, solved);
    isogaze_core::flow::inlet_point_mask(inlet.region.as_str(), solved.points.len(), &points)
}

fn flow_density(case: &CaseDocument) -> Option<f64> {
    match case {
        CaseDocument::Structured(case) => match case.physics {
            Physics::Pipe { density_kg_m3, .. } => Some(density_kg_m3),
            Physics::Cantilever { .. } => None,
        },
        CaseDocument::External(case) => match case.problem() {
            Problem::LaminarPipeFlow(flow) => Some(flow.fluid.density_kg_m3),
            Problem::LinearStaticCantilever(_) => None,
        },
        CaseDocument::General(case) => case
            .capability()
            .is_flow()
            .then(|| case.material_of(&case.bodies()[0]).density_kg_m3)
            .flatten(),
    }
}

fn flow_fields(solved: &Dataset, density: f64) -> Result<Vec<Field>, SolveError> {
    if solved.field(Association::Point, "velocity").is_some() {
        let pressure = values(solved, Association::Point, "pressure", 1)?;
        let velocity = values(solved, Association::Point, "velocity", 3)?;
        return Ok(vec![
            field("speed_m_s", Association::Point, 1, magnitudes(&velocity)),
            field("pressure_pa", Association::Point, 1, pressure),
            field("velocity_m_s", Association::Point, 3, velocity),
        ]);
    }
    let pressure = values(solved, Association::Cell, "p", 1)?
        .into_iter()
        .map(|kinematic| kinematic * density)
        .collect::<Vec<_>>();
    let velocity = values(solved, Association::Cell, "U", 3)?;
    let speed = magnitudes(&velocity);
    let mut fields = Vec::new();
    for (name, components, cells) in [
        ("speed_m_s", 1, speed),
        ("pressure_pa", 1, pressure),
        ("velocity_m_s", 3, velocity),
    ] {
        fields.push(field(
            name,
            Association::Point,
            components,
            means_of_the_cells_around_each_point(solved, components, &cells),
        ));
        fields.push(field(name, Association::Cell, components, cells));
    }
    Ok(fields)
}

fn solid_fields(solved: &Dataset) -> Result<Vec<Field>, SolveError> {
    let mut fields = Vec::new();
    for source in solved.fields.iter() {
        if source.association != Association::Point {
            continue;
        }
        let read = || values(solved, Association::Point, &source.name, source.components);
        let (name, derived) = if source.components == 6
            && let Some(stem) = source.name.strip_suffix("stress_pa")
        {
            let von_mises = read()?.chunks_exact(6).map(von_mises).collect();
            (format!("{stem}von_mises_stress_pa"), von_mises)
        } else if source.components == 3
            && let Some(stem) = source.name.strip_suffix("displacement_m")
        {
            (
                format!("{stem}displacement_magnitude_m"),
                magnitudes(&read()?),
            )
        } else {
            continue;
        };
        fields.push(field(&name, Association::Point, 1, derived));
    }
    fields.sort_by_key(|field| !field.name.ends_with("von_mises_stress_pa"));
    fields.extend(solved.fields.iter().cloned());
    Ok(fields)
}

fn field(name: &str, association: Association, components: usize, values: Vec<f64>) -> Field {
    Field {
        name: name.into(),
        association,
        components,
        values: NumericBuffer::F64(values.into()),
    }
}

fn values(
    solved: &Dataset,
    association: Association,
    name: &str,
    components: usize,
) -> Result<Vec<f64>, SolveError> {
    let field = solved
        .field(association, name)
        .filter(|field| field.components == components)
        .ok_or_else(|| SolveError::Failed(format!("the solver result has no field {name}")))?;
    Ok((0..field.values.len())
        .map(|index| field.values.value_f64(index).unwrap_or(f64::NAN))
        .collect())
}

fn magnitudes(vectors: &[f64]) -> Vec<f64> {
    vectors
        .chunks_exact(3)
        .map(|vector| vector.iter().map(|part| part * part).sum::<f64>().sqrt())
        .collect()
}

fn von_mises(stress: &[f64]) -> f64 {
    let [xx, yy, zz, shear @ ..] = stress else {
        return f64::NAN;
    };
    let normal = (xx - yy).powi(2) + (yy - zz).powi(2) + (zz - xx).powi(2);
    let shear: f64 = shear.iter().map(|part| part * part).sum();
    (0.5 * normal + 3.0 * shear).sqrt()
}

fn means_of_the_cells_around_each_point(
    solved: &Dataset,
    components: usize,
    cells: &[f64],
) -> Vec<f64> {
    let mut sums = vec![0.0; solved.points.len() * components];
    let mut counts = vec![0_u32; solved.points.len()];
    let mut start = 0;
    for (cell, &end) in cells
        .chunks_exact(components)
        .zip(solved.cells.offsets.iter())
    {
        for &point in &solved.cells.connectivity[start..end as usize] {
            let point = point as usize;
            counts[point] += 1;
            for (component, value) in cell.iter().enumerate() {
                sums[point * components + component] += value;
            }
        }
        start = end as usize;
    }
    for (sum, count) in sums.chunks_exact_mut(components).zip(counts) {
        for value in sum {
            *value /= f64::from(count.max(1));
        }
    }
    sums
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn stored(case: &str, dataset: Value) -> tempfile::NamedTempFile {
        let case: Value = serde_json::from_str(case).unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        let result = format!(
            "{{\"schema_version\": 1, \"provenance\": {{\"solver\": \"any\", \"case\": {case}}}, \"dataset\": {dataset}}}"
        );
        std::fs::write(file.path(), result).unwrap();
        file
    }

    fn two_wedges(fields: Value) -> Value {
        json!({
            "schema_version": 1,
            "source_generation": 7,
            "points": [
                [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]
            ],
            "cells": {
                "types": [13, 13],
                "offsets": [6, 12],
                "connectivity": [0, 1, 2, 4, 5, 6, 0, 2, 3, 4, 6, 7]
            },
            "fields": fields
        })
    }

    fn read(dataset: &Dataset, association: Association, name: &str) -> Vec<f64> {
        let field = dataset.field(association, name).unwrap();
        (0..field.values.len())
            .map(|index| field.values.value_f64(index).unwrap())
            .collect()
    }

    #[test]
    fn a_flow_result_is_shown_in_metres_per_second_and_pascals() {
        let file = stored(
            include_str!("../../../fixtures/phase06/pipe.json"),
            two_wedges(json!([
                {"name": "p", "association": "cell", "components": 1, "values": [0.002, 0.004]},
                {"name": "U", "association": "cell", "components": 3,
                 "values": [3.0, 4.0, 0.0, 0.0, 0.0, 1.0]}
            ])),
        );
        assert!(is_solver_result(file.path()));
        let shown = read_solver_result(file.path()).unwrap();
        assert_eq!(shown.source_generation, SOURCE_GENERATION);
        assert_eq!(read(&shown, Association::Cell, "speed_m_s"), [5.0, 1.0]);
        assert_eq!(read(&shown, Association::Cell, "pressure_pa"), [2.0, 4.0]);
        assert_eq!(
            read(&shown, Association::Point, "speed_m_s"),
            [3.0, 5.0, 3.0, 1.0, 3.0, 5.0, 3.0, 1.0]
        );
        assert_eq!(
            read(&shown, Association::Point, "velocity_m_s")[..6],
            [1.5, 2.0, 0.5, 3.0, 4.0, 0.0]
        );
    }

    fn elmer_duct() -> tempfile::NamedTempFile {
        let file = stored(
            include_str!("../../../fixtures/phase12/engine-comparison/project-duct/case.json"),
            two_wedges(json!([
                {"name": "pressure", "association": "point", "components": 1, "values": vec![0.14;8]},
                {"name": "velocity", "association": "point", "components": 3,
                 "values": ([0.003,0.004,0.].repeat(8))}
            ])),
        );
        let mut result: Value =
            serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        result["provenance"]["solver"] = json!("elmer");
        result["evidence"] = json!({
            "problem":"general","analysis":"flow","capability":"laminar-flow-general","outputs":{},
            "patches":[
                {"name":"inlet","faces":3,"area_m2":0.0004,"outward_flow_m3_s":-4e-7,"mean_pressure_pa":0.14},
                {"name":"outlet","faces":3,"area_m2":0.0004,"outward_flow_m3_s":4e-7,"mean_pressure_pa":0.0}
            ]
        });
        std::fs::write(file.path(), serde_json::to_vec(&result).unwrap()).unwrap();
        file
    }

    #[test]
    fn elmer_duct_view_uses_nodal_si_fields_without_scaling_pressure() {
        let file = elmer_duct();
        let view = read_solver_view(file.path(), &Default::default()).unwrap();
        assert_eq!(
            read(&view.dataset, Association::Point, "pressure_pa"),
            [0.14; 8]
        );
        assert_eq!(
            read(&view.dataset, Association::Point, "speed_m_s"),
            [0.005; 8]
        );
        assert_eq!(
            read(&view.dataset, Association::Point, "velocity_m_s")[..3],
            [0.003, 0.004, 0.]
        );
    }

    #[test]
    fn elmer_duct_view_retains_the_named_openings() {
        let file = elmer_duct();
        let stored: StoredResult =
            serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        let evidence = serde_json::from_value(stored.evidence.unwrap()).unwrap();
        assert!(crate::boundary_flow::for_result(&stored.provenance.case, &evidence).is_some());
    }

    #[test]
    fn a_solid_result_gains_von_mises_stress_and_the_size_of_the_displacement() {
        let repeated = |tuple: &[f64]| tuple.repeat(8);
        let file = stored(
            include_str!("../../../fixtures/phase06/cantilever.json"),
            two_wedges(json!([
                {"name": "displacement_m", "association": "point", "components": 3,
                 "values": repeated(&[0.0, 3.0, 4.0])},
                {"name": "stress_pa", "association": "point", "components": 6,
                 "values": repeated(&[100.0, 0.0, 0.0, 10.0, 0.0, 0.0])}
            ])),
        );
        let shown = read_solver_result(file.path()).unwrap();
        assert_eq!(
            read(&shown, Association::Point, "displacement_magnitude_m"),
            [5.0; 8]
        );
        for stress in read(&shown, Association::Point, "von_mises_stress_pa") {
            assert!((stress - 10_300.0_f64.sqrt()).abs() < 1e-9);
        }
        assert!(shown.field(Association::Point, "stress_pa").is_some());
    }

    #[test]
    fn a_project_is_not_a_solver_result() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), r#"{"schema_version": 1, "name": "pipe"}"#).unwrap();
        assert!(!is_solver_result(file.path()));
        assert!(read_solver_result(file.path()).is_err());
        assert!(!is_solver_result(Path::new("missing.json")));
    }
}

#[cfg(test)]
mod project_inlet_tests {
    use super::*;

    #[test]
    fn a_staged_legacy_result_recovers_its_named_inlet() {
        let Some(path) = std::env::var_os("ISOGAZE_STAGED_FLOW_DEMO") else {
            return;
        };
        let dataset = read_solver_result(Path::new(&path)).unwrap();
        use isogaze_core::flow::{Seeds, TraceOptions, inlet_label, streamlines};
        assert_eq!(inlet_label(&dataset), Some("inlet"));
        let (lines, traces) = streamlines(
            &dataset,
            Association::Point,
            "velocity_m_s",
            Seeds::default(),
            TraceOptions::default(),
            || false,
        )
        .unwrap();
        assert!(!lines.points.is_empty());
        assert!(traces.iter().all(|trace| trace.seed[0] < 0.001));
    }
}
