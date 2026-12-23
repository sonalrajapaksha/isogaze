use super::derived::cell_corners;
use crate::Dataset;

pub(super) struct CellsOfPoints {
    starts: Vec<u64>,
    cells: Vec<u64>,
}

impl CellsOfPoints {
    pub(super) fn new(dataset: &Dataset, includes: impl Fn(u8) -> bool) -> Self {
        let mut starts = vec![0_u64; dataset.points.len() + 1];
        let chosen = |cell: &usize| includes(dataset.cells.types[*cell]);
        let count = dataset.cells.types.len();
        for cell in (0..count).filter(chosen) {
            for &corner in cell_corners(&dataset.cells, cell) {
                starts[corner as usize + 1] += 1;
            }
        }
        for point in 1..starts.len() {
            starts[point] += starts[point - 1];
        }
        let mut next = starts.clone();
        let mut cells = vec![0; starts[starts.len() - 1] as usize];
        for cell in (0..count).filter(chosen) {
            for &corner in cell_corners(&dataset.cells, cell) {
                let slot = &mut next[corner as usize];
                cells[*slot as usize] = cell as u64;
                *slot += 1;
            }
        }
        Self { starts, cells }
    }

    pub(super) fn of(&self, point: u64) -> &[u64] {
        let point = point as usize;
        &self.cells[self.starts[point] as usize..self.starts[point + 1] as usize]
    }
}
