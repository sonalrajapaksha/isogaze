use crate::shape::{MAX_NODES, element};

use super::{FormatError, Mesh};

#[derive(Clone, Copy)]
pub(super) struct ElementLayout {
    kind: u8,
    order: &'static [usize],
}

impl ElementLayout {
    fn vtk(kind: u8) -> Self {
        Self { kind, order: &[] }
    }

    fn ordered(kind: u8, order: &'static [usize]) -> Self {
        Self { kind, order }
    }

    pub(super) fn count(self) -> usize {
        if self.kind == 1 {
            1
        } else {
            element(self.kind)
                .expect("element layout uses a supported VTK type")
                .nodes
        }
    }

    pub(super) fn append(self, mesh: &mut Mesh, input: &[u64]) -> Result<(), FormatError> {
        self.append_to(input, |kind, indices| mesh.cell(kind, indices))
    }

    pub(super) fn append_to(
        self,
        input: &[u64],
        insert: impl FnOnce(u8, &[u64]) -> Result<(), FormatError>,
    ) -> Result<(), FormatError> {
        if input.len() != self.count() {
            return Err(FormatError::Malformed("incorrect number of element nodes"));
        }
        if self.order.is_empty() {
            return insert(self.kind, input);
        }
        let mut ordered = [0; MAX_NODES];
        for (point, &index) in ordered.iter_mut().zip(self.order) {
            *point = input[index];
        }
        insert(self.kind, &ordered[..input.len()])
    }
}

pub(super) fn gmsh(kind: u32) -> Result<ElementLayout, FormatError> {
    use ElementLayout as Layout;
    Ok(match kind {
        15 => Layout::vtk(1),
        1 => Layout::vtk(3),
        2 => Layout::vtk(5),
        3 => Layout::vtk(9),
        4 => Layout::vtk(10),
        5 => Layout::vtk(12),
        6 => Layout::vtk(13),
        7 => Layout::vtk(14),
        8 => Layout::vtk(21),
        9 => Layout::vtk(22),
        10 => Layout::vtk(28),
        11 => Layout::ordered(24, &[0, 1, 2, 3, 4, 5, 6, 7, 9, 8]),
        12 => Layout::ordered(
            29,
            &[
                0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 13, 9, 16, 18, 19, 17, 10, 12, 14, 15, 22, 23, 21,
                24, 20, 25, 26,
            ],
        ),
        16 => Layout::vtk(23),
        17 => Layout::ordered(
            25,
            &[
                0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 13, 9, 16, 18, 19, 17, 10, 12, 14, 15,
            ],
        ),
        18 => Layout::ordered(26, &[0, 1, 2, 3, 4, 5, 6, 9, 7, 12, 14, 13, 8, 10, 11]),
        19 => Layout::ordered(27, &[0, 1, 2, 3, 4, 5, 8, 10, 6, 7, 9, 11, 12]),
        _ => return Err(FormatError::Unsupported("unsupported Gmsh element type")),
    })
}

pub(super) fn inp(kind: &str) -> Result<ElementLayout, FormatError> {
    use ElementLayout as Layout;
    Ok(Layout::vtk(match kind {
        "T3D3" => return Ok(Layout::ordered(21, &[0, 2, 1])),
        "C3D4" => 10,
        "C3D8" | "C3D8R" => 12,
        "C3D6" => 13,
        "C3D5" => 14,
        "S3" | "CPS3" | "CPE3" => 5,
        "S4" | "S4R" | "CPS4" | "CPE4" => 9,
        "T3D2" => 3,
        "S6" | "S6R" | "CPS6" | "CPS6R" | "CPE6" | "CPE6R" => 22,
        "S8" | "S8R" | "S8R5" | "CPS8" | "CPS8R" | "CPE8" | "CPE8R" => 23,
        "C3D10" | "C3D10M" | "C3D10R" | "C3D10T" => 24,
        "C3D20" | "C3D20R" | "C3D20T" | "C3D20RT" => 25,
        "C3D15" | "C3D15R" | "C3D15T" => 26,
        _ => return Err(FormatError::Unsupported("unsupported INP element type")),
    }))
}

pub(super) fn frd(kind: u64) -> Result<ElementLayout, FormatError> {
    use ElementLayout as Layout;
    Ok(match kind {
        1 => Layout::vtk(12),
        2 => Layout::vtk(13),
        3 => Layout::vtk(10),
        4 => Layout::ordered(
            25,
            &[
                0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 12, 13, 14, 15,
            ],
        ),
        5 => Layout::ordered(26, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 13, 14, 9, 10, 11]),
        6 => Layout::vtk(24),
        7 => Layout::vtk(5),
        8 => Layout::vtk(22),
        9 => Layout::vtk(9),
        10 => Layout::vtk(23),
        11 => Layout::vtk(3),
        12 => Layout::vtk(21),
        _ => return Err(FormatError::Unsupported("unsupported FRD element type")),
    })
}
