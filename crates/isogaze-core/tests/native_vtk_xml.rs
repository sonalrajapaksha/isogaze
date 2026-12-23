use std::fs;

use isogaze_core::{
    formats::{Format, FormatError, read_mesh, read_mesh_bytes, write_dataset},
    vtk_xml::parse_vtu_ascii,
};
use tempfile::tempdir;

const CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");
const IMAGE: &str = r#"<VTKFile type="ImageData" byte_order="LittleEndian">
<ImageData WholeExtent="1 2 0 1 0 0" Origin="0 0 0" Spacing="1 1 1">
<Piece Extent="1 2 0 1 0 0"/>
</ImageData></VTKFile>"#;

#[test]
fn vtu_native_decoding_agrees_with_original_streaming_reader() {
    assert_eq!(
        read_mesh_bytes(CUBE.as_bytes(), Format::Vtu, 5).unwrap(),
        parse_vtu_ascii(CUBE, 5).unwrap(),
    );
}

#[test]
fn adjacent_pieces_keep_their_own_indices() {
    let directory = tempdir().unwrap();
    let prefix = directory.path();
    for name in ["a.vti", "b.vti"] {
        fs::write(prefix.join(name), IMAGE).unwrap();
    }
    let manifest = prefix.join("image.pvti");
    fs::write(&manifest, r#"<VTKFile type="PImageData"><PImageData GhostLevel="0"><Piece Source="a.vti"/><Piece Source="b.vti"/></PImageData></VTKFile>"#).unwrap();
    let dataset = read_mesh(&manifest, Format::Pvti, 1).unwrap();
    assert_eq!(&*dataset.cells.connectivity, &[0, 1, 3, 2, 4, 5, 7, 6]);
    assert_eq!(&*dataset.cells.types, &[9, 9]);
    assert_eq!(dataset.bounds().unwrap(), [[1., 2.], [0., 1.], [0., 0.]]);
}

#[test]
fn collection_rejects_parent_and_recursive_references() {
    let directory = tempdir().unwrap();
    let manifest = directory.path().join("image.pvti");
    for reference in ["../image.vti", "image.pvti", "/a.vti", "C:\\a.vti"] {
        let xml = format!(
            r#"<VTKFile type="PImageData"><PImageData><Piece Source="{reference}"/></PImageData></VTKFile>"#
        );
        fs::write(&manifest, xml).unwrap();
        assert!(read_mesh(&manifest, Format::Pvti, 1).is_err());
    }
}

#[test]
fn xml_truncations_and_decompression_bombs_are_rejected() {
    for cut in 0..IMAGE.trim_end().len() {
        assert!(
            read_mesh_bytes(&IMAGE.as_bytes()[..cut], Format::Vti, 1).is_err(),
            "{cut}"
        );
    }
    let corrupt = br#"<VTKFile type="PolyData" byte_order="LittleEndian" compressor="vtkZLibDataCompressor">
    <PolyData><Piece NumberOfPoints="3" NumberOfVerts="0" NumberOfLines="0" NumberOfStrips="0" NumberOfPolys="0">
    <Points><DataArray type="Float64" NumberOfComponents="3" format="binary">AQAAAP////8AAAAAAQAAAA==AA==</DataArray></Points>
    </Piece></PolyData></VTKFile>"#;
    assert!(matches!(
        read_mesh_bytes(corrupt, Format::Vtp, 1),
        Err(FormatError::Limit)
    ));
}

#[test]
fn polydata_writer_preserves_cell_fields_when_grouping_cells() {
    let source = br#"<VTKFile type="UnstructuredGrid" byte_order="LittleEndian"><UnstructuredGrid>
    <Piece NumberOfPoints="3" NumberOfCells="2"><Points>
    <DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray></Points>
    <Cells><DataArray type="Int64" Name="connectivity">0 1 2 1</DataArray>
    <DataArray type="Int64" Name="offsets">3 4</DataArray><DataArray type="UInt8" Name="types">5 1</DataArray></Cells>
    <CellData><DataArray type="UInt64" Name="cell">9223372036854775812 9223372036854775813</DataArray></CellData>
    </Piece></UnstructuredGrid></VTKFile>"#;
    let original = read_mesh_bytes(source, Format::Vtu, 1).unwrap();
    let directory = tempdir().unwrap();
    let path = directory.path().join("mesh.vtp");
    write_dataset(&path, Format::Vtp, &original).unwrap();
    let reread = read_mesh(&path, Format::Vtp, 1).unwrap();
    assert_eq!(&*reread.cells.types, &[1, 5]);
    assert_eq!(
        reread.fields[0].values,
        isogaze_core::NumericBuffer::U64(vec![9223372036854775813, 9223372036854775812].into())
    );
}
