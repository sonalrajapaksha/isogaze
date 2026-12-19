use isogaze_core::{
    Association,
    graph::CancellationToken,
    vtk_multiblock::{MultiblockCatalog, MultiblockError},
};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn selects_nested_leaf_without_visiting_other_files() {
    let dir = std::env::temp_dir().join(format!(
        "isogaze-vtm-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let manifest = dir.join("mesh.vtm");
    fs::write(&manifest, r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><DataSet index="0" file="absent.vtu"/><Block index="2"><DataSet index="5" name="cube" file="cube.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#).unwrap();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    fs::copy(fixture, dir.join("cube.vtu")).unwrap();
    let catalog = MultiblockCatalog::open(&manifest).unwrap();
    assert_eq!(catalog.blocks.len(), 2);
    assert_eq!(catalog.blocks[1].indices, [2, 5]);
    let projection = [(Association::Cell, "pressure".to_owned())];
    let dataset = catalog.read_block(&[2, 5], 7, Some(&projection)).unwrap();
    assert_eq!(dataset.fields.len(), 1);
    assert_eq!(
        dataset
            .field(Association::Cell, "pressure")
            .unwrap()
            .values
            .value_f64(0),
        Some(135.0)
    );
    assert!(matches!(
        catalog.read_block(&[0], 7, None),
        Err(MultiblockError::Io { .. })
    ));
    assert!(matches!(
        catalog.read_block(&[2], 7, None),
        Err(MultiblockError::MissingBlock(_))
    ));
    let token = CancellationToken::default();
    token.cancel();
    assert!(matches!(
        MultiblockCatalog::open_cancellable(&manifest, &token),
        Err(MultiblockError::Cancelled)
    ));
    assert!(matches!(
        catalog.read_block_cancellable(&[2, 5], 7, None, &token),
        Err(MultiblockError::Cancelled)
    ));
    fs::remove_dir_all(dir).unwrap();
}
