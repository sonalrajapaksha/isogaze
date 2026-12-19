//! Deterministic analytic sources used by the headless Phase 02 validation path.

use std::sync::Arc;

use crate::{Association, CellBlock, Dataset, Field, NumericBuffer};

/// Builds a unit hexahedron with the linear pressure field `100 + 10x + 20y + 40z`.
///
/// The point ordering is the canonical VTK_HEXAHEDRON ordering and matches the
/// analytic definition in `docs/data/phase-02-fixtures.md`.
pub fn unit_cube_pressure(source_generation: u64) -> Result<Dataset, crate::DataError> {
    let points = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let pressure = points
        .iter()
        .map(|[x, y, z]| 100.0 + 10.0 * x + 20.0 * y + 40.0 * z)
        .collect::<Vec<f64>>();
    let gradient = [10.0_f32, 20.0, 40.0].repeat(points.len());
    let vertex_index = (0_i8..8).collect::<Vec<_>>();
    let cells = CellBlock {
        types: Arc::from([12_u8]),
        offsets: Arc::from([8_u64]),
        connectivity: Arc::from([0_u64, 1, 2, 3, 4, 5, 6, 7]),
    };
    let fields = vec![
        Field {
            name: "pressure".into(),
            association: Association::Point,
            components: 1,
            values: NumericBuffer::F64(pressure.into()),
        },
        Field {
            name: "grad_pressure".into(),
            association: Association::Point,
            components: 3,
            values: NumericBuffer::F32(gradient.into()),
        },
        Field {
            name: "vertex_index".into(),
            association: Association::Point,
            components: 1,
            values: NumericBuffer::I8(vertex_index.into()),
        },
        Field {
            name: "pressure".into(),
            association: Association::Cell,
            components: 1,
            values: NumericBuffer::F64(Arc::from([135.0])),
        },
        Field {
            name: "cell_id".into(),
            association: Association::Cell,
            components: 1,
            values: NumericBuffer::I64(Arc::from([1_i64])),
        },
        Field {
            name: "zone_id".into(),
            association: Association::Cell,
            components: 1,
            values: NumericBuffer::U32(Arc::from([100_u32])),
        },
    ];
    Dataset::new(source_generation, points, cells, fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vtk_xml::parse_vtu_ascii;

    #[test]
    fn synthetic_cube_exactly_matches_independent_f_cube_fixture() {
        let fixture = include_str!("../../../fixtures/phase-02/f-cube.vtu");
        let imported = parse_vtu_ascii(fixture, 3).unwrap();
        let generated = unit_cube_pressure(3).unwrap();
        assert_eq!(generated, imported);
    }
}
