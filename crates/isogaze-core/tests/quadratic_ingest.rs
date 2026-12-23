use isogaze_core::{
    DataError,
    formats::{Format, FormatError, read_mesh_bytes},
    vtk_xml::{VtkXmlError, parse_vtu_ascii},
};

#[test]
fn native_vtk_ingest_explicitly_refuses_all_seven_quadratic_shapes() {
    for (kind, count) in [
        (21, 3),
        (22, 6),
        (23, 8),
        (24, 10),
        (25, 20),
        (26, 15),
        (27, 13),
    ] {
        let points = (0..count)
            .map(|index| format!("{index} 0 0"))
            .collect::<Vec<_>>()
            .join(" ");
        let indices = (0..count)
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let values = vec!["17"; count].join(" ");
        let xml = format!(
            r#"<VTKFile type="UnstructuredGrid" byte_order="LittleEndian">
<UnstructuredGrid><Piece NumberOfPoints="{count}" NumberOfCells="1">
<Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">{points}</DataArray></Points>
<Cells><DataArray type="Int64" Name="connectivity" format="ascii">{indices}</DataArray>
<DataArray type="Int64" Name="offsets" format="ascii">{count}</DataArray>
<DataArray type="UInt8" Name="types" format="ascii">{kind}</DataArray></Cells>
<PointData><DataArray type="Float64" Name="sample" format="ascii">{values}</DataArray></PointData>
</Piece></UnstructuredGrid></VTKFile>"#
        );
        assert!(
            matches!(parse_vtu_ascii(&xml, 1), Err(VtkXmlError::Data(DataError::QuadraticCellType(value))) if value == kind)
        );
        assert!(
            matches!(read_mesh_bytes(xml.as_bytes(), Format::Vtu, 1), Err(FormatError::Dataset(DataError::QuadraticCellType(value))) if value == kind)
        );
        let legacy = format!(
            "# vtk DataFile Version 3.0\nquadratic\nASCII\nDATASET UNSTRUCTURED_GRID\nPOINTS {count} double\n{points}\nCELLS 1 {}\n{count} {indices}\nCELL_TYPES 1\n{kind}\nPOINT_DATA {count}\nSCALARS sample double 1\nLOOKUP_TABLE default\n{values}\n",
            count + 1,
        );
        assert!(
            matches!(read_mesh_bytes(legacy.as_bytes(), Format::Vtk, 1), Err(FormatError::Dataset(DataError::QuadraticCellType(value))) if value == kind)
        );
    }
}
