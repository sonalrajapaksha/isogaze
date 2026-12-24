use crate::{
    Dataset,
    graph_memory::Tuples,
    operators::{Clip, ClipReach, ClipShape, ClipSide},
};

const POSITION: u64 = 24;
const BLEND: u64 = 24;
const WELD_BUCKET: u64 = 25;
const TETRAHEDRA_IN_A_CELL: u64 = 6;
const PIECE_CORNERS: u64 = 6;
const NEW_POINTS_IN_A_TETRAHEDRON: u64 = 2;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MeshSize {
    pub(crate) points: u64,
    pub(crate) cells: u64,
    pub(crate) corners: u64,
}

impl MeshSize {
    pub(crate) fn of(dataset: &Dataset) -> Self {
        Self {
            points: dataset.points.len() as u64,
            cells: dataset.cells.types.len() as u64,
            corners: dataset.cells.connectivity.len() as u64,
        }
    }

    pub(crate) fn plus(self, other: Self) -> Self {
        Self {
            points: self.points.saturating_add(other.points),
            cells: self.cells.saturating_add(other.cells),
            corners: self.corners.saturating_add(other.corners),
        }
    }

    pub(crate) fn at_most(self, other: Self) -> Self {
        Self {
            points: self.points.min(other.points),
            cells: self.cells.min(other.cells),
            corners: self.corners.min(other.corners),
        }
    }

    fn bytes(self, tuples: &Tuples) -> u64 {
        self.points
            .saturating_mul(tuples.point)
            .saturating_add(self.cells.saturating_mul(tuples.cell + 4))
            .saturating_add(self.corners.saturating_mul(8))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ClipInput {
    pub(crate) whole: MeshSize,
    pub(crate) pieces: MeshSize,
    pub(crate) is_moved: bool,
}

pub(crate) struct ClipNeed {
    pub(crate) peak: u64,
    pub(crate) kept: MeshSize,
    pub(crate) pieces: MeshSize,
}

pub(crate) fn clip_need(
    clip: &Clip,
    source: &Dataset,
    tuples: &Tuples,
    input: ClipInput,
) -> ClipNeed {
    let ClipReach { kept, cut_cells } = clip.reach(source);
    let kept = if input.is_moved {
        input.whole
    } else {
        kept.at_most(input.whole)
    };
    let all = input.whole.plus(input.pieces);
    let growth = all.cells.div_ceil((source.cells.types.len() as u64).max(1));
    let keeps_both = matches!(clip.shape, ClipShape::Box { .. }) && clip.side == ClipSide::Outside;
    let tetrahedra = cut_cells
        .saturating_mul(growth)
        .saturating_mul(TETRAHEDRA_IN_A_CELL);
    let cells = tetrahedra.saturating_mul(1 + u64::from(keeps_both));
    let new = MeshSize {
        points: tetrahedra.saturating_mul(NEW_POINTS_IN_A_TETRAHEDRON),
        cells,
        corners: cells.saturating_mul(PIECE_CORNERS),
    };
    let pieces = input.pieces.plus(new);
    let peak = if matches!(clip.shape, ClipShape::Box { .. }) {
        let every = all.plus(new);
        split_peak(every.points, every, tuples)
            .saturating_add(every.bytes(tuples))
            .saturating_add(18 * every.cells)
    } else {
        split_peak(
            all.points.saturating_add(new.points),
            kept.plus(pieces),
            tuples,
        )
    };
    ClipNeed { peak, kept, pieces }
}

fn split_peak(welded: u64, output: MeshSize, tuples: &Tuples) -> u64 {
    let room = |count: u64| count.checked_next_power_of_two().unwrap_or(u64::MAX);
    let buckets = room(welded.saturating_mul(8) / 7 + 1);
    let weld = buckets
        .saturating_mul(WELD_BUCKET)
        .saturating_add(room(welded).saturating_mul(BLEND))
        .saturating_add(welded);
    let parents = room(output.cells).saturating_mul(9);
    let cells = room(output.cells)
        .saturating_mul(17)
        .saturating_add(room(output.corners).saturating_mul(8));
    let with_every_point = MeshSize {
        points: welded,
        ..output
    };
    let first = with_every_point.bytes(tuples);
    let welding = weld
        .saturating_add(parents)
        .saturating_add(cells)
        .saturating_add(first)
        .saturating_add(welded.saturating_mul(POSITION));
    let used = output.points.min(welded);
    let compacting = first
        .saturating_add(parents)
        .saturating_add(output.cells.saturating_mul(17))
        .saturating_add(room(output.corners).saturating_mul(12))
        .saturating_add(welded.saturating_mul(9))
        .saturating_add(room(used).saturating_mul(8))
        .saturating_add(output.bytes(tuples))
        .saturating_add(used.saturating_mul(POSITION));
    welding.max(compacting)
}
