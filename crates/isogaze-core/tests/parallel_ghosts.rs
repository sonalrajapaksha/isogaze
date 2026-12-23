use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    formats::{Format, FormatError, read_mesh, write_dataset},
    partition::{PartitionError, surface_integral},
};
use tempfile::tempdir;

fn piece(second: bool, flags: bool) -> Dataset {
    let points = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]];
    let mut fields = vec![
        Field {
            name: "vtkGlobalPointIds".into(),
            components: 1,
            association: Association::Point,
            values: NumericBuffer::I64(vec![1, 2, 3, 4].into()),
        },
        Field {
            name: "density".into(),
            components: 1,
            association: Association::Cell,
            values: NumericBuffer::F64(vec![2., 2.].into()),
        },
    ];
    if flags {
        fields.push(Field {
            name: "vtkGhostType".into(),
            components: 1,
            association: Association::Cell,
            values: NumericBuffer::U8(if second { vec![1, 0] } else { vec![0, 1] }.into()),
        });
    }
    Dataset::new(
        1,
        points,
        CellBlock {
            types: vec![5, 5].into(),
            offsets: vec![3, 6].into(),
            connectivity: vec![0, 1, 2, 1, 3, 2].into(),
        },
        fields,
    )
    .unwrap()
}

#[test]
fn parallel_vtu_drops_ghost_cells_and_joins_shared_global_ids() {
    let directory = tempdir().unwrap();
    let folder = directory.path();
    let root = folder.join("model.pvtu");
    std::fs::write(&root, r#"<VTKFile type="PUnstructuredGrid"><PUnstructuredGrid GhostLevel="1">
    <PPointData GlobalIds="vtkGlobalPointIds"><PDataArray type="Int64" Name="vtkGlobalPointIds"/></PPointData>
    <Piece Source="a.vtu"/><Piece Source="b.vtu"/></PUnstructuredGrid></VTKFile>"#).unwrap();
    write_dataset(&folder.join("a.vtu"), Format::Vtu, &piece(false, true)).unwrap();
    write_dataset(&folder.join("b.vtu"), Format::Vtu, &piece(true, true)).unwrap();
    let joined = read_mesh(&root, Format::Pvtu, 1).unwrap();
    assert_eq!(joined.points.len(), 4);
    assert_eq!(joined.cells.types.len(), 2);
    assert_eq!(
        surface_integral(&joined, Association::Cell, "density"),
        Some(2.0)
    );
    assert!(joined.field(Association::Cell, "vtkGhostType").is_none());
    write_dataset(&folder.join("b.vtu"), Format::Vtu, &piece(true, false)).unwrap();
    assert!(matches!(
        read_mesh(&root, Format::Pvtu, 1),
        Err(FormatError::Partition(PartitionError::GhostOwnership))
    ));
}
