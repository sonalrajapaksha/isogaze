use std::collections::BTreeMap;

use crate::{
    Association, Dataset,
    graph::{GraphRevision, NodeId, Operation, StageOperation},
    operators::{
        ContourPolygon, CurvedPieces, Pieces, Plane, SlicePolygon, SurfaceFace, contour_pieces,
        curved_contour_pieces, curved_slice_pieces, first_curved, sliced_cells,
    },
    shape::element,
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
const TETRAHEDRON_CORNERS: u64 = 4;
const PLACE_WEIGHTS: u64 = 400;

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
        let has_pieces = dataset.pieces_of.is_some()
            || dataset
                .cells
                .types
                .iter()
                .any(|&kind| crate::shape::is_quadratic(kind));
        let true_cell = if has_pieces { 4 } else { 0 };
        Self {
            point: POSITION + components(Association::Point),
            cell: 9 + true_cell + components(Association::Cell),
        }
    }

    fn straight_pieces(&self, pieces: Pieces) -> u64 {
        let cells = pieces
            .cells
            .saturating_mul(self.point + self.cell + PLACE_WEIGHTS);
        let corners = pieces.tetrahedra.saturating_mul(TETRAHEDRON_CORNERS * 8);
        VEC_GROWTH * cells.saturating_add(corners)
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
    is_curved: bool,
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
            is_curved: first_curved(dataset).is_some(),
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
                let curved = clip.curved_pieces(source).filter(|_| self.is_curved);
                if let Some(CurvedPieces { all, .. }) = curved {
                    self.is_curved = all.cells == 0;
                    let cells = all.cells.saturating_mul(growth);
                    let tetrahedra = all.tetrahedra.saturating_mul(growth);
                    self.points = self.points.saturating_add(cells);
                    self.cells = self.cells.saturating_add(cells);
                    self.corners = self
                        .corners
                        .saturating_add(tetrahedra.saturating_mul(TETRAHEDRON_CORNERS));
                }
                let tetrahedra = curved.map_or_else(
                    || clip.cut_cells(source).saturating_mul(TETRAHEDRA_IN_A_CELL),
                    |pieces| pieces.cut_tetrahedra,
                );
                let pieces = tetrahedra
                    .saturating_mul(growth)
                    .saturating_mul(PIECES_IN_A_TETRAHEDRON);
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
            Operation::Slice { .. } | Operation::Contour { .. } => self.is_curved = false,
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
        let own = node_bytes(operation, source, source_bytes, &tuples, input.is_curved)
            .saturating_mul(growth);
        total = total.saturating_add(own);
        extents.insert(stage.id, input.after(operation, source));
    }
    total
}

fn node_bytes(
    operation: &Operation,
    source: &Dataset,
    source_bytes: u64,
    tuples: &Tuples,
    is_curved: bool,
) -> u64 {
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
                .map(|&kind| element(kind).map_or(1, |element| element.faces.len().max(1) as u64))
                .sum();
            (faces / 2)
                .saturating_mul(UNPAIRED_FACE + size_of::<SurfaceFace>() as u64)
                .saturating_add(source_bytes)
        }
        Operation::Slice {
            normal,
            offset,
            field,
        } => {
            let plane = Plane {
                normal: *normal,
                offset: *offset,
            };
            let polygon = tuples.polygon(SLICE_CORNERS, size_of::<SlicePolygon>());
            if is_curved {
                let pieces = curved_slice_pieces(source, plane, field);
                return pieces
                    .cells
                    .saturating_mul(polygon)
                    .saturating_add(tuples.straight_pieces(pieces))
                    .saturating_add(3 * distances + SMALLEST_NODE);
            }
            sliced_cells(source, plane)
                .saturating_mul(polygon)
                .saturating_add(distances)
        }
        Operation::Contour { field, value } if is_curved => {
            let polygon = tuples.polygon(CONTOUR_CORNERS, size_of::<ContourPolygon>());
            let pieces = curved_contour_pieces(source, field, *value);
            pieces
                .tetrahedra
                .saturating_mul(polygon)
                .saturating_add(tuples.straight_pieces(pieces))
                .saturating_add(3 * distances)
        }
        Operation::Contour { field, value } => contour_pieces(source, field, *value)
            .saturating_mul(tuples.polygon(CONTOUR_CORNERS, size_of::<ContourPolygon>()))
            .saturating_add(distances),
        Operation::Clip(clip) => match clip.curved_pieces(source).filter(|_| is_curved) {
            Some(CurvedPieces {
                all,
                cut_tetrahedra,
            }) => clip_bytes(source, source_bytes, tuples, cut_tetrahedra)
                .saturating_add(VEC_GROWTH * tuples.straight_pieces(all)),
            None => clip_bytes(
                source,
                source_bytes,
                tuples,
                clip.cut_cells(source).saturating_mul(TETRAHEDRA_IN_A_CELL),
            ),
        },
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

fn clip_bytes(source: &Dataset, source_bytes: u64, tuples: &Tuples, cut_tetrahedra: u64) -> u64 {
    let points = source.points.len() as u64;
    let whole = 2 * source_bytes + VEC_GROWTH * points * (WELDED_POINT + 8 + tuples.point);
    let pieces = cut_tetrahedra.saturating_mul(PIECES_IN_A_TETRAHEDRON);
    whole.saturating_add(pieces.saturating_mul(
        VEC_GROWTH * (PIECE_CORNERS * 8 + tuples.cell + WELDED_POINT + tuples.point),
    ))
}

pub fn dataset_bytes(dataset: &Dataset) -> u64 {
    let cells = &dataset.cells;
    let fields: u64 = dataset
        .fields
        .iter()
        .map(|field| field.values.len() as u64 * 8)
        .sum();
    dataset.points.len() as u64 * POSITION
        + cells.types.len() as u64
        + (cells.offsets.len() + cells.connectivity.len()) as u64 * 8
        + dataset
            .pieces_of
            .as_ref()
            .map_or(0, |cells| cells.len() as u64 * 4)
        + fields
}
