use isogaze_core::{
    Association, NumericBuffer,
    formats::{Format, read_mesh_bytes},
};

#[test]
fn legacy_binary_preserves_points_and_tuples_after_cached_ranges() {
    let mut bytes = b"# vtk DataFile Version 5.1\nrange metadata\nBINARY\nDATASET UNSTRUCTURED_GRID\nPOINTS 4 double\n".to_vec();
    let points = [
        [0.0_f64, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    bytes.extend(points.iter().flatten().flat_map(|v| v.to_be_bytes()));
    bytes.extend(b"\nMETADATA\nINFORMATION 1\nNAME L2_NORM_RANGE LOCATION vtkDataArray\nDATA 2 0 1 \n\nCELLS 2 4\nOFFSETS vtktypeint64\n");
    bytes.extend([0_i64, 4].into_iter().flat_map(i64::to_be_bytes));
    bytes.extend(b"\nCONNECTIVITY vtktypeint64\n");
    bytes.extend([0_i64, 1, 2, 3].into_iter().flat_map(i64::to_be_bytes));
    bytes.extend(b"\nCELL_TYPES 1\n");
    bytes.extend(10_i32.to_be_bytes());
    bytes.extend(b"\nPOINT_DATA 4\nFIELD FieldData 2\nscalar 1 4 vtktypeint64\n");
    let ids = [1_i64 << 54, (1 << 54) + 1, (1 << 54) + 2, (1 << 54) + 3];
    bytes.extend(ids.into_iter().flat_map(i64::to_be_bytes));
    bytes.extend(b"\nMETADATA\nINFORMATION 0\nvector 3 4 double\n");
    bytes.extend(points.iter().flatten().flat_map(|v| v.to_be_bytes()));
    bytes.extend(
        b"\nMETADATA\nINFORMATION 1\nNAME L2_NORM_RANGE LOCATION vtkDataArray\nDATA 2 0 1 \n",
    );
    let grid = read_mesh_bytes(&bytes, Format::Vtk, 1).unwrap();
    assert_eq!(&*grid.points, &points);
    assert_eq!(&*grid.cells.types, &[10]);
    assert_eq!(&*grid.cells.offsets, &[4]);
    assert_eq!(&*grid.cells.connectivity, &[0, 1, 2, 3]);
    assert_eq!(
        grid.field(Association::Point, "scalar").unwrap().values,
        NumericBuffer::I64(ids.into())
    );
    let vector = grid.field(Association::Point, "vector").unwrap();
    assert_eq!(vector.components, 3);
    assert_eq!(
        vector.values,
        NumericBuffer::F64(points.into_iter().flatten().collect())
    );
}
