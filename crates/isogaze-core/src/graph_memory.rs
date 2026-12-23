use crate::{
    Association, Dataset,
    graph::{GraphRevision, Operation, StageOperation},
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

pub fn estimate_graph_peak_bytes(graph: &GraphRevision, source: &Dataset) -> u64 {
    let source_bytes = dataset_bytes(source).max(SMALLEST_NODE);
    let tuples = Tuples::of(source);
    graph
        .stages()
        .iter()
        .filter_map(|stage| match &stage.operation {
            StageOperation::Analysis(operation) => Some(operation),
            _ => None,
        })
        .map(|operation| node_bytes(operation, source, source_bytes, &tuples))
        .fold(source_bytes, u64::saturating_add)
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
        Operation::Calculator(_) | Operation::Warp(_) => source_bytes
            .saturating_add(source.points.len().max(source.cells.types.len()) as u64 * POSITION),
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
            .saturating_mul(DIRECTED_EDGE) as u64,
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
