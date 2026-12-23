use isogaze_core::{
    CellBlock, DataError, Dataset,
    formats::{Format, read_mesh_bytes},
    vtk_xml::parse_vtu_ascii,
};

#[test]
fn native_vtk_ingest_keeps_the_nodes_of_every_quadratic_shape() {
    for (kind, count) in [
        (21, 3),
        (22, 6),
        (23, 8),
        (24, 10),
        (25, 20),
        (26, 15),
        (27, 13),
        (28, 9),
        (29, 27),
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
        let kept = |mesh: &Dataset| {
            assert_eq!(&*mesh.cells.types, &[kind]);
            let expected: Vec<u64> = (0..count as u64).collect();
            assert_eq!(&*mesh.cells.connectivity, expected.as_slice());
        };
        kept(&parse_vtu_ascii(&xml, 1).unwrap());
        kept(&read_mesh_bytes(xml.as_bytes(), Format::Vtu, 1).unwrap());
        let short = xml.replace(
            &format!(">{count}</DataArray>"),
            &format!(">{}</DataArray>", count - 1),
        );
        assert!(parse_vtu_ascii(&short, 1).is_err());
        let legacy = format!(
            "# vtk DataFile Version 3.0\nquadratic\nASCII\nDATASET UNSTRUCTURED_GRID\nPOINTS {count} double\n{points}\nCELLS 1 {}\n{count} {indices}\nCELL_TYPES 1\n{kind}\nPOINT_DATA {count}\nSCALARS sample double 1\nLOOKUP_TABLE default\n{values}\n",
            count + 1,
        );
        kept(&read_mesh_bytes(legacy.as_bytes(), Format::Vtk, 1).unwrap());
    }
}

#[test]
fn a_quadratic_cell_with_a_missing_node_is_refused() {
    let cells = CellBlock {
        types: vec![24].into(),
        offsets: vec![9].into(),
        connectivity: (0..9).collect(),
    };
    assert_eq!(
        Dataset::new(1, vec![[0.0; 3]; 10], cells, Vec::new()).unwrap_err(),
        DataError::InvalidCellArity {
            cell_type: 24,
            actual: 9,
            expected: 10
        }
    );
}
