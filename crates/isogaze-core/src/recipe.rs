//! Headless execution recipe for the Phase 02 analytic F-CUBE scene.

use thiserror::Error;

use crate::{
    Association, Dataset,
    execution::{ExecutionError, ExecutionOutput, execute_graph},
    graph::{CancellationToken, GraphError, GraphRevision, Node, NodeId, Operation},
};

#[derive(Debug, Error, PartialEq)]
pub enum RecipeError {
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error(transparent)]
    Execution(#[from] ExecutionError),
    #[error("recipe cancelled before {0}")]
    Cancelled(&'static str),
    #[error("recipe graph returned unexpected outputs")]
    UnexpectedOutputs,
    #[error("F-CUBE recipe requires a source generation greater than zero")]
    InvalidSourceGeneration,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FcubeRecipeReport {
    pub revision: u64,
    pub graph_signature: u64,
    pub source_generation: u64,
    pub surface_face_count: usize,
    pub surface_area: f64,
    pub slice_point_count: usize,
    pub slice_area: f64,
    pub slice_pressure_range: Option<(f64, f64)>,
    pub slice_pressure_area_mean: Option<f64>,
    pub contour_point_count: usize,
    pub contour_area: f64,
    pub contour_centroid: Option<[f64; 3]>,
    pub selected_cell_indices: Vec<usize>,
    pub point_probe_pressure: Option<f64>,
    pub cell_probe_pressure: Option<f64>,
}

/// Runs the initial F-CUBE scene through all five analytic Phase 02 operators.
///
/// The method and geometry scope is the single canonical axis-aligned hexahedron defined in
/// `docs/data/phase-02-fixtures.md`. This recipe records one static probe sample; it does not
/// claim a time-dependent pressure history.
pub fn execute_f_cube_recipe(
    dataset: &Dataset,
    revision: u64,
    cancellation: &CancellationToken,
) -> Result<FcubeRecipeReport, RecipeError> {
    if dataset.source_generation == 0 {
        return Err(RecipeError::InvalidSourceGeneration);
    }
    let source = Node {
        id: NodeId(1),
        operation: Operation::Source {
            generation: dataset.source_generation,
        },
        inputs: vec![],
    };
    let graph = GraphRevision::build(
        revision,
        vec![
            source,
            Node {
                id: NodeId(2),
                operation: Operation::Surface,
                inputs: vec![NodeId(1)],
            },
            Node {
                id: NodeId(3),
                operation: Operation::Slice {
                    field: "pressure".into(),
                    normal: [0.0, 0.0, 1.0],
                    offset: 0.5,
                },
                inputs: vec![NodeId(1)],
            },
            Node {
                id: NodeId(4),
                operation: Operation::Contour {
                    field: "pressure".into(),
                    value: 135.0,
                },
                inputs: vec![NodeId(1)],
            },
            Node {
                id: NodeId(5),
                operation: Operation::Threshold {
                    field: "pressure".into(),
                    minimum: 135.0,
                    maximum: 135.0,
                },
                inputs: vec![NodeId(1)],
            },
            Node {
                id: NodeId(6),
                operation: Operation::Probe {
                    point: [0.5, 0.5, 0.5],
                },
                inputs: vec![NodeId(1)],
            },
        ],
    )?;

    check_cancelled(cancellation, "surface")?;
    let mut outputs = execute_graph(
        &graph,
        std::sync::Arc::new(dataset.clone()),
        revision,
        cancellation,
    )?;
    let (
        Some(ExecutionOutput::Surface(surface)),
        Some(ExecutionOutput::Slice(slice)),
        Some(ExecutionOutput::Contour(contour)),
        Some(ExecutionOutput::Threshold(threshold)),
        Some(ExecutionOutput::Probe(probe)),
    ) = (
        outputs.remove(&NodeId(2)),
        outputs.remove(&NodeId(3)),
        outputs.remove(&NodeId(4)),
        outputs.remove(&NodeId(5)),
        outputs.remove(&NodeId(6)),
    )
    else {
        return Err(RecipeError::UnexpectedOutputs);
    };

    Ok(FcubeRecipeReport {
        revision: graph.revision,
        graph_signature: graph.signature,
        source_generation: dataset.source_generation,
        surface_face_count: surface.faces.len(),
        surface_area: surface.total_area,
        slice_point_count: slice.points.len(),
        slice_area: slice.area,
        slice_pressure_range: slice.value_range(),
        slice_pressure_area_mean: slice.area_weighted_mean(),
        contour_point_count: contour.points.len(),
        contour_area: contour.area,
        contour_centroid: contour.centroid(),
        selected_cell_indices: threshold.result.selected_cell_indices,
        point_probe_pressure: probe
            .field(Association::Point, "pressure")
            .and_then(|field| field.values.first().copied()),
        cell_probe_pressure: probe
            .field(Association::Cell, "pressure")
            .and_then(|field| field.values.first().copied()),
    })
}

fn check_cancelled(
    cancellation: &CancellationToken,
    operation: &'static str,
) -> Result<(), RecipeError> {
    if cancellation.is_cancelled() {
        Err(RecipeError::Cancelled(operation))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{synthetic::unit_cube_pressure, vtk_xml::parse_vtu_ascii};

    const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

    #[test]
    fn executes_surface_slice_contour_threshold_and_probe_against_real_fixture() {
        let data = parse_vtu_ascii(F_CUBE, 4).unwrap();
        let report = execute_f_cube_recipe(&data, 3, &CancellationToken::default()).unwrap();
        assert_eq!(report.revision, 3);
        assert_eq!(report.source_generation, 4);
        assert_ne!(report.graph_signature, 0);
        assert_eq!(report.surface_face_count, 6);
        assert_eq!(report.surface_area, 6.0);
        assert_eq!(report.slice_point_count, 4);
        assert_eq!(report.slice_area, 1.0);
        assert_eq!(report.slice_pressure_range, Some((120.0, 150.0)));
        assert_eq!(report.slice_pressure_area_mean, Some(135.0));
        assert_eq!(report.contour_point_count, 4);
        assert!((report.contour_area - 21.0_f64.sqrt() / 4.0).abs() < 1e-12);
        let centroid = report.contour_centroid.unwrap();
        assert!(
            centroid
                .iter()
                .all(|coordinate| (*coordinate - 0.5).abs() < 1e-12)
        );
        assert_eq!(report.selected_cell_indices, vec![0]);
        assert_eq!(report.point_probe_pressure, Some(135.0));
        assert_eq!(report.cell_probe_pressure, Some(135.0));
    }

    #[test]
    fn cancellation_stops_before_the_next_operator_and_prior_data_is_unchanged() {
        let data = unit_cube_pressure(1).unwrap();
        let before = data.clone();
        let token = CancellationToken::default();
        token.cancel();
        assert_eq!(
            execute_f_cube_recipe(&data, 1, &token),
            Err(RecipeError::Cancelled("surface"))
        );
        assert_eq!(data, before);
    }
}
