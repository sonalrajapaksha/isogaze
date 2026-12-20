use isogaze_core::{
    graph::CancellationToken,
    resources::{Budget, ResourceError, Resources},
    vtk_bounds::{
        BoundsError, catalog_vtu_ascii_with_bounds, catalog_vtu_ascii_with_bounds_admitted,
        catalog_vtu_ascii_with_bounds_cancellable,
    },
    vtk_xml::{VtkXmlError, read_vtu_ascii},
};
use std::path::PathBuf;

fn unique_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "isogaze-bounds-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn streaming_bounds_match_full_dataset_and_reject_bad_points() {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    let (catalog, bounds) = catalog_vtu_ascii_with_bounds(&fixture).unwrap();
    assert_eq!(catalog.number_of_points, 8);
    assert_eq!(bounds, read_vtu_ascii(&fixture, 1).unwrap().bounds());

    let dir = unique_dir("bad");
    let invalid = dir.join("invalid.vtu");
    let data = std::fs::read_to_string(&fixture)
        .unwrap()
        .replace("0.0 0.0 0.0", "NaN 0.0 0.0");
    std::fs::write(&invalid, data).unwrap();
    assert!(matches!(
        catalog_vtu_ascii_with_bounds(&invalid),
        Err(BoundsError::Payload(_))
    ));

    // Markup / entity reference inside point payload must be rejected.
    let entity = dir.join("entity.vtu");
    let entity_data = std::fs::read_to_string(&fixture)
        .unwrap()
        .replace("0.0 0.0 0.0", "0.0 &amp; 0.0");
    std::fs::write(&entity, entity_data).unwrap();
    assert!(matches!(
        catalog_vtu_ascii_with_bounds(&entity),
        Err(BoundsError::Payload(_))
    ));

    // Invalid XML / metadata AFTER <Points> must still be caught in the single pass.
    let bad_after = dir.join("bad_after.vtu");
    let bad_after_xml = r#"<VTKFile type="UnstructuredGrid"><UnstructuredGrid><Piece NumberOfPoints="1" NumberOfCells="1"><Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">1.5 -2.5 3.25</DataArray></Points><Cells><DataArray type="Float64" Name="connectivity" format="ascii">0</DataArray></Cells></Piece></UnstructuredGrid></VTKFile>"#;
    std::fs::write(&bad_after, bad_after_xml).unwrap();
    assert!(matches!(
        catalog_vtu_ascii_with_bounds(&bad_after),
        Err(BoundsError::Catalog(
            VtkXmlError::UnsupportedArrayDtype { .. }
        ))
    ));

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bounds_discovery_respects_budget_and_cancellation() {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");

    // Pre-cancelled token returns Cancelled immediately.
    let cancelled = CancellationToken::default();
    cancelled.cancel();
    assert!(matches!(
        catalog_vtu_ascii_with_bounds_cancellable(&fixture, &cancelled),
        Err(BoundsError::Cancelled)
    ));

    // Too-small budget refuses without opening.
    let tiny = Budget::new(Resources {
        memory: 1024,
        disk: 0,
        ..Resources::default()
    });
    assert!(matches!(
        catalog_vtu_ascii_with_bounds_admitted(&fixture, &tiny, &CancellationToken::default()),
        Err(BoundsError::Resource(ResourceError::TooLarge))
    ));
    assert_eq!(tiny.used(), Resources::default());
    assert!(tiny.snapshot().refusals >= 2);

    // Tight 64 KiB budget succeeds via minimum buffer fallback and releases lease.
    let tight = Budget::new(Resources {
        memory: 64 * 1024,
        disk: 0,
        ..Resources::default()
    });
    let (catalog, bounds) =
        catalog_vtu_ascii_with_bounds_admitted(&fixture, &tight, &CancellationToken::default())
            .unwrap();
    assert_eq!(catalog.number_of_points, 8);
    assert_eq!(bounds, Some([[0.0, 1.0], [0.0, 1.0], [0.0, 1.0]]));
    assert_eq!(tight.used(), Resources::default());
    assert_eq!(tight.peak_used().memory, 64 * 1024);
}
