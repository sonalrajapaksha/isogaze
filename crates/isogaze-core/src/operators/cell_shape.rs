use crate::{
    CellBlock,
    shape::{Element, element},
};

pub(super) fn cell_shape(cell_type: u8) -> Option<&'static Element> {
    element(cell_type).filter(|element| element.dimension == 3)
}

pub(crate) fn solid_cells(
    cells: &CellBlock,
) -> impl Iterator<Item = (usize, &'static Element, &[u64])> {
    let mut start = 0_usize;
    cells
        .types
        .iter()
        .zip(cells.offsets.iter())
        .enumerate()
        .filter_map(move |(cell_index, (&cell_type, &end))| {
            let corners = &cells.connectivity[start..end as usize];
            start = end as usize;
            cell_shape(cell_type).map(|shape| (cell_index, shape, corners))
        })
}
