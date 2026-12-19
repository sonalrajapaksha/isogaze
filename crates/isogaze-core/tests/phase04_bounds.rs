use isogaze_core::{
    vtk_bounds::{BoundsError, catalog_vtu_ascii_with_bounds},
    vtk_xml::read_vtu_ascii,
};
use std::path::PathBuf;
#[test]
fn streaming_bounds_match_full_dataset_and_reject_bad_points() {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    let (catalog, bounds) = catalog_vtu_ascii_with_bounds(&fixture).unwrap();
    assert_eq!(catalog.number_of_points, 8);
    assert_eq!(bounds, read_vtu_ascii(&fixture, 1).unwrap().bounds());
    let dir = std::env::temp_dir().join(format!(
        "isogaze-bounds-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let invalid = dir.join("invalid.vtu");
    let data = std::fs::read_to_string(fixture)
        .unwrap()
        .replace("0.0 0.0 0.0", "NaN 0.0 0.0");
    std::fs::write(&invalid, data).unwrap();
    assert!(matches!(
        catalog_vtu_ascii_with_bounds(&invalid),
        Err(BoundsError::Payload(_))
    ));
    std::fs::remove_dir_all(dir).unwrap();
}
