use isogaze_core::vtk_series::read_vtu_series;
use std::{path::PathBuf, sync::Arc};

#[test]
fn validated_series_shares_topology_and_preserves_geometry() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase-03/openfoam-channel/channel.pvd");
    let series = read_vtu_series(path).unwrap();
    let first = &series.frames[0].dataset;
    for frame in &series.frames[1..] {
        assert!(Arc::ptr_eq(
            &first.cells.connectivity,
            &frame.dataset.cells.connectivity
        ));
        assert!(Arc::ptr_eq(
            &first.cells.offsets,
            &frame.dataset.cells.offsets
        ));
        assert!(Arc::ptr_eq(&first.cells.types, &frame.dataset.cells.types));
        assert_eq!(frame.dataset.cells, first.cells);
    }
}
