use std::collections::BTreeMap;

use crate::{
    Association, Dataset,
    graph::{GraphRevision, NodeId, Operation, StageOperation},
    operators::{ContourPolygon, Plane, SlicePolygon, SurfaceFace, contour_pieces, sliced_cells},
};

const SMALLEST_NODE: u64 = 4096;
const VEC_GROWTH: u64 = 2;
const POSITION: u64 = size_of::<[f64; 3]>() as u64;
const WELDED_POINT: u64 = 72;
const UNPAIRED_FACE: u64 = 100;
const SLICE_CORNERS: u64 = 6;
const CONTOUR_CORNERS: u64 = 4;
const TENSOR: u64 = 72;
const DIRECTED_EDGE: usize = 48;
const TETRAHEDRA_IN_A_CELL: u64 = 6;
const PIECES_IN_A_TETRAHEDRON: u64 = 2;
const PIECE_CORNERS: u64 = 6;
const LARGEST_FORMULA: u64 = 3;

struct Tuples {
    point: u64,
    cell: u64,
}

impl Tuples {
    fn of(dataset: &Dataset) -> Self {
        let components = |association: Association| {
            dataset
                .fields
                .iter()
                .filter(|field| field.association == association)
                .map(|field| field.components as u64 * 8)
                .sum::<u64>()
        };
        Self {
            point: POSITION + components(Association::Point),
            cell: 9 + components(Association::Cell),
        }
    }

    fn polygon(&self, corners: u64, typed: usize) -> u64 {
        let typed_result = VEC_GROWTH * (typed as u64 + 2 * corners * (POSITION + 8));
        let welded = VEC_GROWTH * corners * (WELDED_POINT + 8);
        let output = corners * (self.point + 8) + (corners / 2) * self.cell;
        typed_result + welded + output
    }
}

#[derive(Clone, Copy)]
struct Extent {
    points: u64,
    cells: u64,
    corners: u64,
    point_parts: u64,
    cell_parts: u64,
}

impl Extent {
    fn of(dataset: &Dataset) -> Self {
        let parts = |association: Association| {
            dataset
                .fields
                .iter()
                .filter(|field| field.association == association)
                .map(|field| field.components as u64)
                .sum()
        };
        Self {
            points: dataset.points.len() as u64,
            cells: dataset.cells.types.len() as u64,
            corners: dataset.cells.connectivity.len() as u64,
            point_parts: parts(Association::Point),
            cell_parts: parts(Association::Cell),
        }
    }

    fn bytes(self) -> u64 {
        let points = self.points.saturating_mul(POSITION + 8 * self.point_parts);
        let cells = self.cells.saturating_mul(9 + 8 * self.cell_parts);
        points
            .saturating_add(cells)
            .saturating_add(self.corners.saturating_mul(8))
    }

    fn add_parts(&mut self, association: Association, parts: u64) {
        match association {
            Association::Point => self.point_parts += parts,
            Association::Cell => self.cell_parts += parts,
        }
    }

    fn after(mut self, operation: &Operation, source: &Dataset) -> Self {
        match operation {
            Operation::Clip(clip) => {
                let growth = self.cells.div_ceil(source.cells.types.len().max(1) as u64);
                let pieces = clip
                    .cut_cells(source)
                    .saturating_mul(growth)
                    .saturating_mul(TETRAHEDRA_IN_A_CELL * PIECES_IN_A_TETRAHEDRON);
                self.points = self.points.saturating_add(pieces);
                self.cells = self.cells.saturating_add(pieces);
                self.corners = self
                    .corners
                    .saturating_add(pieces.saturating_mul(PIECE_CORNERS));
            }
            Operation::Calculator(calculator) => {
                self.add_parts(calculator.association, LARGEST_FORMULA);
            }
            Operation::Derivative(derivative) => {
                let parts = derivative.quantity.components(LARGEST_FORMULA as usize);
                self.add_parts(derivative.association, parts as u64);
            }
            Operation::Convert {
                to: Association::Cell,
            } => self.cell_parts += self.point_parts,
            Operation::Convert {
                to: Association::Point,
            } => self.point_parts += self.cell_parts,
            _ => {}
        }
        self
    }
}

pub fn estimate_graph_peak_bytes(graph: &GraphRevision, source: &Dataset) -> u64 {
    let source_bytes = dataset_bytes(source).max(SMALLEST_NODE);
    let tuples = Tuples::of(source);
    let start = Extent::of(source);
    let mut extents: BTreeMap<NodeId, Extent> = BTreeMap::new();
    let mut total = source_bytes;
    for stage in graph.ordered_stages() {
        let StageOperation::Analysis(operation) = &stage.operation else {
            continue;
        };
        let input = stage
            .inputs
            .first()
            .and_then(|input| extents.get(&input.source.stage))
            .copied()
            .unwrap_or(start);
        let growth = input.bytes().div_ceil(start.bytes().max(1)).max(1);
        let own = node_bytes(operation, source, source_bytes, &tuples).saturating_mul(growth);
        total = total.saturating_add(own);
        extents.insert(stage.id, input.after(operation, source));
    }
    total
}

fn node_bytes(operation: &Operation, source: &Dataset, source_bytes: u64, tuples: &Tuples) -> u64 {
    let distances = source.points.len() as u64 * 8;
    let own = match operation {
        Operation::Source { .. } => return 0,
        Operation::Probe { .. } => 0,
        Operation::Streamlines { seeds, options, .. } => {
            crate::flow::streamline_peak_bytes(source, *seeds, *options)
        }
        Operation::Surface => {
            let faces: u64 = source
                .cells
                .types
                .iter()
                .map(|kind| match kind {
                    10 => 4,
                    12 => 6,
                    13 | 14 => 5,
                    _ => 1,
                })
                .sum();
            (faces / 2)
                .saturating_mul(UNPAIRED_FACE + size_of::<SurfaceFace>() as u64)
                .saturating_add(source_bytes)
        }
        Operation::Slice { normal, offset, .. } => {
            let plane = Plane {
                normal: *normal,
                offset: *offset,
            };
            sliced_cells(source, plane)
                .saturating_mul(tuples.polygon(SLICE_CORNERS, size_of::<SlicePolygon>()))
                .saturating_add(distances)
        }
        Operation::Contour { field, value } => contour_pieces(source, field, *value)
            .saturating_mul(tuples.polygon(CONTOUR_CORNERS, size_of::<ContourPolygon>()))
            .saturating_add(distances),
        Operation::Clip(clip) => clip_bytes(source, source_bytes, tuples, clip.cut_cells(source)),
        Operation::Calculator(_) | Operation::Warp(_) => source_bytes.saturating_add(
            source.points.len().max(source.cells.types.len()) as u64 * 2 * POSITION,
        ),
        Operation::Derivative(_) => {
            let largest = source.points.len().max(source.cells.types.len()) as u64;
            source_bytes
                .saturating_add(source.cells.connectivity.len() as u64 * 8)
                .saturating_add(largest * (3 * TENSOR + 2 * POSITION))
        }
        Operation::Convert { .. } => {
            let largest = source.points.len().max(source.cells.types.len()) as u64;
            source_bytes
                .saturating_add(source.cells.connectivity.len() as u64 * 8)
                .saturating_add(largest.saturating_mul(tuples.point + tuples.cell))
        }
        Operation::Integrate => source
            .cells
            .connectivity
            .len()
            .saturating_mul(DIRECTED_EDGE)
            .saturating_add(source_bytes as usize) as u64,
        Operation::Threshold { .. } => source_bytes.saturating_add(distances),
    };
    own.saturating_add(SMALLEST_NODE)
}

fn clip_bytes(source: &Dataset, source_bytes: u64, tuples: &Tuples, cut: u64) -> u64 {
    let points = source.points.len() as u64;
    let whole = 2 * source_bytes + VEC_GROWTH * points * (WELDED_POINT + 8 + tuples.point);
    let pieces = cut.saturating_mul(TETRAHEDRA_IN_A_CELL * PIECES_IN_A_TETRAHEDRON);
    whole.saturating_add(pieces.saturating_mul(
        VEC_GROWTH * (PIECE_CORNERS * 8 + tuples.cell + WELDED_POINT + tuples.point),
    ))
}

fn dataset_bytes(dataset: &Dataset) -> u64 {
    let cells = &dataset.cells;
    let fields: u64 = dataset
        .fields
        .iter()
        .map(|field| field.values.len() as u64 * 8)
        .sum();
    dataset.points.len() as u64 * POSITION
        + cells.types.len() as u64
        + (cells.offsets.len() + cells.connectivity.len()) as u64 * 8
        + fields
}
