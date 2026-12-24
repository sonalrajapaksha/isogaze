use std::{
    alloc::{GlobalAlloc, Layout, System},
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    execution::{ExecutionOutput, estimate_filter_bytes, execute_graph},
    graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
    operators::{Clip, ClipShape, ClipSide, Warp, WarpBy},
};

struct CountingAllocator;

static HELD: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ALONE: Mutex<()> = Mutex::new(());

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let held = HELD.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(held, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(pointer, layout) }
    }
}

fn block(side: usize, fields: usize) -> Arc<Dataset> {
    let row = side + 1;
    let points: Vec<[f64; 3]> = (0..row * row * row)
        .map(|at| [at % row, at / row % row, at / row / row].map(|part| part as f64 / side as f64))
        .collect();
    let connectivity: Vec<u64> = (0..side * side * side)
        .flat_map(|cell| {
            let first = cell / side / side * row * row + cell / side % side * row + cell % side;
            let base = [first, first + 1, first + 1 + row, first + row];
            base.into_iter()
                .chain(base.map(|point| point + row * row))
                .map(|point| point as u64)
        })
        .collect();
    let fields = (0..fields)
        .map(|index| Field {
            name: format!("field {index}"),
            association: Association::Point,
            components: 1,
            values: NumericBuffer::F32(
                points
                    .iter()
                    .map(|[x, _, z]| (x + index as f64 * z) as f32)
                    .collect(),
            ),
        })
        .collect();
    let count = side * side * side;
    Arc::new(
        Dataset::new(
            1,
            points,
            CellBlock {
                types: vec![12; count].into(),
                offsets: (1..=count as u64).map(|cell| 8 * cell).collect(),
                connectivity: connectivity.into(),
            },
            fields,
        )
        .unwrap(),
    )
}

fn chain(operations: Vec<Operation>) -> GraphRevision {
    let source = Node {
        id: NodeId(1),
        operation: Operation::Source { generation: 1 },
        inputs: vec![],
    };
    let filters = operations
        .into_iter()
        .enumerate()
        .map(|(index, operation)| Node {
            id: NodeId(index as u64 + 2),
            operation,
            inputs: vec![NodeId(index as u64 + 1)],
        });
    GraphRevision::build(1, std::iter::once(source).chain(filters).collect()).unwrap()
}

fn peak_of(
    graph: &GraphRevision,
    source: &Arc<Dataset>,
) -> (u64, BTreeMap<NodeId, ExecutionOutput>) {
    let before = HELD.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let outputs =
        execute_graph(graph, Arc::clone(source), 1, &CancellationToken::default()).unwrap();
    ((PEAK.load(Ordering::Relaxed) - before) as u64, outputs)
}

fn plane(offset: f64) -> Operation {
    Operation::Clip(Clip {
        shape: ClipShape::Plane {
            normal: [1.0, 0.0, 0.0],
            offset,
        },
        side: ClipSide::Inside,
        whole_cells: false,
    })
}

fn contour() -> Operation {
    Operation::Contour {
        field: "field 0".into(),
        value: 0.513,
    }
}

fn warp() -> Operation {
    Operation::Warp(Warp {
        by: WarpBy::Scalar {
            field: "field 0".into(),
            direction: [1.0, 0.0, 0.0],
        },
        scale: Some(0.7),
    })
}

fn cases() -> Vec<(&'static str, Vec<Operation>)> {
    let shape = |shape, side| {
        Operation::Clip(Clip {
            shape,
            side,
            whole_cells: false,
        })
    };
    let corners = ClipShape::Box {
        low: [0.21; 3],
        high: [0.83; 3],
    };
    let ball = ClipShape::Sphere {
        center: [0.5; 3],
        radius: 0.4,
    };
    let slice = |offset| Operation::Slice {
        normal: [0.0, 0.0, 1.0],
        offset,
        field: "field 0".into(),
    };
    vec![
        ("clip on a layer", vec![plane(0.5)]),
        ("clip through cells", vec![plane(0.513)]),
        ("clip that keeps all", vec![plane(2.0)]),
        ("clip of a clip", vec![plane(0.513), plane(0.27)]),
        ("box inside", vec![shape(corners, ClipSide::Inside)]),
        ("box outside", vec![shape(corners, ClipSide::Outside)]),
        ("sphere inside", vec![shape(ball, ClipSide::Inside)]),
        ("sphere outside", vec![shape(ball, ClipSide::Outside)]),
        ("slice", vec![slice(0.513)]),
        ("clip and slice", vec![plane(0.513), slice(0.513)]),
        ("contour", vec![contour()]),
        ("warp", vec![warp()]),
        ("warp and clip", vec![warp(), plane(0.513)]),
        ("clip and contour", vec![plane(0.513), contour()]),
        (
            "clip, warp and slice",
            vec![plane(0.513), warp(), slice(0.513)],
        ),
        ("probe", vec![Operation::Probe { point: [0.4; 3] }]),
        ("surface", vec![Operation::Surface]),
    ]
}

#[test]
fn the_estimate_covers_the_measured_peak_and_stays_close_to_it() {
    let _alone = ALONE.lock().unwrap();
    for (side, fields) in [(28, 2), (20, 6)] {
        let source = block(side, fields);
        for (name, operations) in cases() {
            let graph = chain(operations);
            let estimate = estimate_filter_bytes(&graph, &source);
            let (peak, _) = peak_of(&graph, &source);
            assert!(peak <= estimate, "{side} {name}: {estimate} {peak}");
            if name.starts_with("clip") {
                assert!(estimate <= 2 * peak, "{side} {name}: {estimate} {peak}");
            }
            if name == "slice" {
                let cells = source.cells.types.len() as u64;
                assert!(peak <= 40 * cells, "{side} {name}: {peak}");
            }
        }
    }
}
