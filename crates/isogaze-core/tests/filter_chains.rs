mod support;

use isogaze_core::{
    Association, Dataset,
    execution::{ExecutionError, ExecutionOutput, estimate_graph_peak_bytes, execute_graph},
    filters::{FilterChain, SavedFilter},
    graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
    operators::{OperatorError, extract_surface, probe},
    project::PreviewProject,
    publication::GraphOutputs,
    workflow::{build_workflow_graph, default_project_for_source, execute_workflow, open_source},
};
use std::sync::Arc;
use support::*;

fn slice(normal: [f64; 3], offset: f64) -> Operation {
    Operation::Slice {
        field: "speed".into(),
        normal,
        offset,
    }
}

fn contour(value: f64) -> Operation {
    Operation::Contour {
        field: "speed".into(),
        value,
    }
}

fn chain(steps: Vec<Operation>) -> GraphRevision {
    let mut nodes = vec![Node {
        id: NodeId(1),
        operation: Operation::Source { generation: 1 },
        inputs: vec![],
    }];
    for (index, operation) in steps.into_iter().enumerate() {
        nodes.push(Node {
            id: NodeId(index as u64 + 2),
            operation,
            inputs: vec![NodeId(index as u64 + 1)],
        });
    }
    GraphRevision::build(1, nodes).unwrap()
}

fn run(source: Dataset, steps: Vec<Operation>) -> Result<GraphOutputs, ExecutionError> {
    execute_graph(
        &chain(steps),
        Arc::new(source),
        1,
        &CancellationToken::default(),
    )
}

fn last(outputs: &GraphOutputs) -> &Dataset {
    outputs.values().next_back().unwrap().dataset().unwrap()
}

#[test]
fn a_contour_of_a_slice_and_a_slice_of_a_contour_give_the_same_line() {
    let unit_line = |steps: Vec<Operation>, kind: u8, size: f64| {
        let outputs = run(grid(kind, 4, size, straight), steps).unwrap();
        let line = last(&outputs).clone();
        assert!(line.cells.types.iter().all(|&kind| kind == 4));
        assert_linear_fields(&line, size);
        length(&line) / size
    };
    for kind in KINDS {
        for size in SIZES {
            let z = slice([0.0, 0.0, 1.0], 0.375 * size);
            let level = 3.0 + 10.0 * 0.3 - 4.0 * 0.5 + 7.0 * 0.375;
            let a = unit_line(vec![z.clone(), contour(level)], kind, size);
            let b = unit_line(vec![contour(level), z], kind, size);
            let whole = ((0.4_f64).powi(2) + 1.0).sqrt();
            assert_close(a, whole, "contour of a slice");
            assert_close(b, whole, "slice of a contour");
        }
    }
}

#[test]
fn two_slices_give_a_line_and_three_give_a_point() {
    for kind in KINDS {
        for size in SIZES {
            let outputs = run(
                grid(kind, 3, size, straight),
                vec![
                    slice([0.0, 0.0, 1.0], 0.4 * size),
                    slice([1.0, 0.0, 0.0], 0.6 * size),
                    slice([0.0, 2.0, 0.0], 0.5 * size),
                ],
            )
            .unwrap();
            let line = outputs[&NodeId(3)].dataset().unwrap();
            assert_close(length(line), size, "line");
            let point = last(&outputs);
            assert_eq!(point.cells.types.as_ref(), [1]);
            for (part, expected) in point.points[0].into_iter().zip([0.6, 0.25, 0.4]) {
                assert_close(part, expected * size, "point");
            }
            assert_linear_fields(point, size);
        }
    }
}

#[test]
fn a_slice_dataset_has_the_area_of_the_section_and_shares_its_points() {
    for kind in KINDS {
        for size in SIZES {
            let outputs = run(
                grid(kind, 3, size, straight),
                vec![slice([1.0, 1.0, 0.0], size)],
            )
            .unwrap();
            let ExecutionOutput::Slice(typed) = &outputs[&NodeId(2)] else {
                panic!("a slice gives a slice");
            };
            assert_close(area(&typed.dataset), 2.0_f64.sqrt() * size * size, "area");
            assert_close(typed.area, area(&typed.dataset), "typed area");
            assert!(typed.dataset.points.len() < typed.points.len());
            assert!(typed.dataset.field(Association::Cell, "number").is_some());
            assert_linear_fields(&typed.dataset, size);
        }
    }
}

#[test]
fn the_surface_is_closed_and_measured_for_skewed_cells() {
    let expected = |shape: Shear| {
        let origin = shape([0.0; 3]);
        let [x, y, z] =
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|a| sub(shape(a), origin));
        2.0 * (norm(cross(x, y)) + norm(cross(y, z)) + norm(cross(z, x)))
    };
    for shape in [straight as Shear, skewed] {
        for kind in KINDS {
            for size in SIZES {
                let mesh = grid(kind, 3, size, shape);
                let (typed, surface) = extract_surface(&mesh).unwrap();
                assert_close(area(&surface), expected(shape) * size * size, "surface");
                assert_close(typed.total_area, area(&surface), "typed area");
                let sum = typed.faces.iter().fold([0.0; 3], |sum, face| {
                    std::array::from_fn(|axis| sum[axis] + face.area * face.outward_normal[axis])
                });
                assert!(norm(sum) < 1e-9 * size * size, "{kind} is not closed");
                let volume: f64 = typed
                    .faces
                    .iter()
                    .map(|face| face.area * dot(face.outward_normal, face.vertices[0]) / 3.0)
                    .sum();
                assert!(volume > 0.0, "{kind} points inward");
                assert_linear_fields(&surface, size);
                assert_eq!(surface.points.len(), 56);
            }
        }
    }
}

#[test]
fn a_box_beside_tetrahedra_has_no_face_between_them() {
    let layer = |x: f64| [[x, 0.0, 0.0], [x, 1.0, 0.0], [x, 1.0, 1.0], [x, 0.0, 1.0]];
    let points = [layer(0.0), layer(1.0), layer(2.0)].concat();
    for flip in [false, true] {
        let tetrahedra = if flip {
            [
                [4, 5, 7, 8],
                [5, 6, 7, 10],
                [5, 9, 10, 8],
                [7, 8, 10, 11],
                [5, 7, 8, 10],
            ]
        } else {
            [
                [4, 5, 6, 9],
                [4, 6, 7, 11],
                [4, 8, 9, 11],
                [6, 9, 10, 11],
                [4, 6, 9, 11],
            ]
        };
        let mut cells = vec![(12, vec![0, 1, 2, 3, 4, 5, 6, 7])];
        cells.extend(tetrahedra.map(|corners| (10, corners.to_vec())));
        let (typed, _) = extract_surface(&dataset(points.clone(), &cells, 1.0)).unwrap();
        assert_close(typed.total_area, 10.0, "surface");
    }
}

#[test]
fn a_probe_is_exact_for_a_linear_field_in_skewed_cells() {
    for shape in [straight as Shear, skewed] {
        for kind in KINDS {
            for size in SIZES {
                let mesh = grid(kind, 2, size, shape);
                for inside in [
                    [0.31, 0.72, 0.13],
                    [0.5, 0.5, 0.5],
                    [0.0, 1.0, 1.0],
                    [0.25; 3],
                ] {
                    let point = shape(inside).map(|part| part * size);
                    let found = probe(&mesh, point).unwrap();
                    let value = found.interpolated_point_scalar("speed").unwrap();
                    assert!(
                        (value - linear(shape(inside))).abs() < 1e-8,
                        "{kind} {size} {inside:?} {value}"
                    );
                    assert!(found.cell_scalar("number").is_some());
                }
                let outside = shape([1.1, 0.5, 0.5]).map(|part| part * size);
                assert!(matches!(
                    probe(&mesh, outside),
                    Err(OperatorError::PointOutsideDomain { .. })
                ));
            }
        }
    }
}

#[test]
fn a_threshold_gives_its_cells_to_the_next_filter() {
    let threshold = Operation::Threshold {
        field: "number".into(),
        minimum: 0.0,
        maximum: 3.0,
    };
    let outputs = run(
        grid(12, 2, 1.0, straight),
        vec![threshold, Operation::Surface, slice([1.0, 0.0, 0.0], 0.25)],
    )
    .unwrap();
    let kept = outputs[&NodeId(2)].dataset().unwrap();
    assert_eq!((kept.cells.types.len(), kept.points.len()), (4, 18));
    assert_close(area(outputs[&NodeId(3)].dataset().unwrap()), 4.0, "surface");
    assert_close(length(last(&outputs)), 3.0, "section of the skin");
}

#[test]
fn an_empty_result_stays_empty_and_a_plane_along_a_surface_is_refused() {
    let outside = slice([0.0, 0.0, 1.0], 9.0);
    let outputs = run(
        grid(10, 1, 1.0, straight),
        vec![outside, contour(5.0), Operation::Surface],
    )
    .unwrap();
    assert!(
        outputs
            .values()
            .skip(1)
            .all(|output| output.dataset().unwrap().cells.types.is_empty())
    );

    let middle = slice([0.0, 0.0, 1.0], 0.5);
    let error = run(grid(10, 1, 1.0, straight), vec![middle.clone(), middle]).unwrap_err();
    assert!(matches!(
        error,
        ExecutionError::Operator {
            node: NodeId(3),
            source: OperatorError::LiesInPlane
        }
    ));
}

#[test]
fn the_memory_estimate_grows_with_a_chain_and_covers_its_datasets() {
    let mesh = grid(12, 8, 1.0, straight);
    let steps = vec![slice([0.0, 0.0, 1.0], 0.4), contour(5.0)];
    let one = estimate_graph_peak_bytes(&chain(steps[..1].to_vec()), &mesh);
    let two = estimate_graph_peak_bytes(&chain(steps.clone()), &mesh);
    assert!(two > one);
    let outputs = run(mesh, steps).unwrap();
    let held: usize = outputs
        .values()
        .filter_map(ExecutionOutput::dataset)
        .map(|dataset| {
            dataset.points.len() * 24
                + dataset.cells.connectivity.len() * 8
                + dataset.cells.types.len() * 9
                + dataset
                    .fields
                    .iter()
                    .map(|field| field.values.len() * 8)
                    .sum::<usize>()
        })
        .sum();
    assert!(two > held as u64);
}

#[test]
fn a_project_keeps_its_filter_chain_and_an_older_project_still_opens() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    let source = open_source(&path).unwrap();
    let mut project = default_project_for_source(&source, path.with_file_name("p.json")).unwrap();
    let older = project.to_json().unwrap();
    assert!(!older.contains("filters"));
    assert_eq!(
        FilterChain::of(&PreviewProject::from_json(&older).unwrap()).unwrap(),
        FilterChain::default()
    );

    let chain = FilterChain {
        nodes: vec![SavedFilter {
            id: 7,
            input: 3,
            operation: Operation::Contour {
                field: "pressure".into(),
                value: 0.1 + 135.0,
            },
        }],
        inputs: [(4, 3)].into(),
        hidden: vec![4],
        removed: vec![5],
    };
    chain.store(&mut project).unwrap();
    let reopened = PreviewProject::from_json(&project.to_json().unwrap()).unwrap();
    assert_eq!(FilterChain::of(&reopened).unwrap(), chain);
    assert_eq!(
        build_workflow_graph(&reopened, 1, 1).unwrap().signature,
        build_workflow_graph(&project, 1, 1).unwrap().signature
    );
    let outputs = execute_workflow(&reopened, &source, 1, &CancellationToken::default()).unwrap();
    let line = outputs.filters[&NodeId(7)].dataset().unwrap();
    assert!(length(line) > 0.5);
}

fn cube_project(chain: &FilterChain) -> (PreviewProject, isogaze_core::workflow::OpenedSource) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    let source = open_source(&path).unwrap();
    let mut project = default_project_for_source(&source, path.with_file_name("p.json")).unwrap();
    chain.store(&mut project).unwrap();
    (project, source)
}

#[test]
fn a_standard_filter_that_the_user_removed_does_not_run_and_cannot_fail_the_project() {
    let chain = |removed: Vec<u64>| FilterChain {
        nodes: vec![SavedFilter {
            id: 7,
            input: 1,
            operation: Operation::Surface,
        }],
        removed,
        ..FilterChain::default()
    };
    let run = |removed: Vec<u64>| {
        let (mut project, source) = cube_project(&chain(removed));
        project.contour.field = "absent".into();
        project.probe_point = [900.0; 3];
        execute_workflow(&project, &source, 1, &CancellationToken::default())
            .map(|outputs| outputs.graph_outputs(source.frame_dataset(0).unwrap()))
    };
    let outputs = run(vec![4, 6]).unwrap();
    let ids: Vec<_> = outputs.keys().map(|id| id.0).collect();
    assert_eq!(ids, [1, 2, 3, 5, 7]);
    let ids: Vec<_> = run((2..=6).collect()).unwrap().into_keys().collect();
    assert_eq!(ids, [NodeId(1), NodeId(7)]);
    assert!(run(vec![2]).is_err());
}

#[test]
fn a_filter_on_a_removed_standard_filter_is_refused() {
    let (project, _) = cube_project(&FilterChain {
        inputs: [(4, 3)].into(),
        removed: vec![3],
        ..FilterChain::default()
    });
    let error = build_workflow_graph(&project, 1, 1).unwrap_err();
    assert!(error.to_string().contains("missing input"), "{error}");
}

#[test]
fn a_failed_filter_is_named_with_its_reason() {
    let filter = |id, input, operation| SavedFilter {
        id,
        input,
        operation,
    };
    let (project, source) = cube_project(&FilterChain {
        nodes: vec![
            filter(
                7,
                1,
                Operation::Contour {
                    field: "absent".into(),
                    value: 1.0,
                },
            ),
            filter(8, 7, Operation::Surface),
        ],
        ..FilterChain::default()
    });
    let message = execute_workflow(&project, &source, 1, &CancellationToken::default())
        .unwrap_err()
        .to_string();
    for part in ["7", "contour", "absent"] {
        assert!(message.contains(part), "{message}");
    }
}

#[test]
fn a_plane_alone_cuts_geometry_and_preserves_point_vectors_and_cell_fields() {
    let operation: Operation =
        serde_json::from_str(r#"{"kind":"slice","normal":[0.0,0.0,1.0],"offset":0.4}"#).unwrap();
    for kind in KINDS {
        let source = grid(kind, 3, 1.0, straight);
        let outputs = run(source.clone(), vec![operation.clone()]).unwrap();
        let ExecutionOutput::Slice(section) = &outputs[&NodeId(2)] else {
            panic!("Expected a slice");
        };
        assert_close(section.area, 1.0, "slice area");
        assert_eq!(section.area_weighted_mean(), None);
        assert!(
            section
                .polygons
                .iter()
                .all(|polygon| polygon.values.is_empty())
        );
        assert_linear_fields(&section.dataset, 1.0);
        let field = section.dataset.field(Association::Cell, "number").unwrap();
        let original = source.field(Association::Cell, "number").unwrap();
        assert_eq!(field.values.dtype(), original.values.dtype());
        assert!(section.polygons.iter().all(|polygon| {
            (0..field.tuple_count())
                .any(|i| field.values.value_f64(i) == original.values.value_f64(polygon.cell_index))
        }));
        let empty_fields =
            Dataset::new(1, source.points.to_vec(), source.cells, Vec::new()).unwrap();
        let output = run(empty_fields, vec![operation.clone()]).unwrap();
        assert_eq!(
            output[&NodeId(2)].dataset().unwrap().cells,
            section.dataset.cells
        );
    }
}

#[test]
fn contouring_a_cell_field_requires_an_explicit_conversion() {
    let error = run(
        grid(12, 3, 1.0, straight),
        vec![Operation::Contour {
            field: "number".into(),
            value: 1.5,
        }],
    )
    .unwrap_err();
    assert!(matches!(
        error,
        ExecutionError::Operator {
            source: OperatorError::CellContourField { .. },
            ..
        }
    ));
    assert!(
        error
            .to_string()
            .contains("Convert Cell field 'number' to Point")
    );
}
