use isogaze_core::{
    Association,
    vtk_series::{SeriesError, read_selected_vtu_frame},
    vtk_xml::read_vtu_ascii,
};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn reads_only_the_selected_payload_and_preserves_values() {
    let dir = std::env::temp_dir().join(format!(
        "isogaze-select-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let manifest = dir.join("series.pvd");
    let xml = r#"<VTKFile type="Collection"><Collection><DataSet timestep="0" file="missing.vtu"/><DataSet timestep="1" file="selected.vtu"/></Collection></VTKFile>"#;
    fs::write(&manifest, xml).unwrap();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    let selected = dir.join("selected.vtu");
    fs::copy(&fixture, &selected).unwrap();
    let result = read_selected_vtu_frame(&manifest, 1, 42).unwrap();
    assert_eq!(result.frame.time, 1.0);
    assert_eq!(*result.frame.dataset, read_vtu_ascii(&fixture, 42).unwrap());
    assert_eq!(
        result
            .frame
            .dataset
            .field(Association::Point, "pressure")
            .unwrap()
            .values
            .value_f64(0),
        Some(100.0)
    );
    assert_eq!(result.manifest_bytes_read, xml.len() as u64);
    assert_eq!(
        result.frame_bytes_read,
        fs::metadata(&selected).unwrap().len()
    );
    assert_eq!(result.frame_files_opened, 1);
    assert!(matches!(
        read_selected_vtu_frame(&manifest, 0, 42),
        Err(SeriesError::MissingFrameFile { frame_index: 0, .. })
    ));
    assert!(matches!(
        read_selected_vtu_frame(&manifest, 2, 42),
        Err(SeriesError::FrameIndexOutOfRange { frame_count: 2, .. })
    ));
    assert!(matches!(
        read_selected_vtu_frame(&manifest, 1, 0),
        Err(SeriesError::InvalidSourceGeneration { .. })
    ));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn admitted_selection_refuses_and_holds_lease_until_drop() {
    use isogaze_core::{
        graph::CancellationToken,
        resources::{Budget, ResourceError, Resources},
        vtk_series::read_selected_vtu_frame_admitted,
    };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase-03/openfoam-channel/channel.pvd");
    let path = if path.exists() {
        path
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-time.pvd")
    };
    let limit = Resources {
        memory: 1024 * 1024,
        disk: 0,
        ..Resources::default()
    };
    let budget = Budget::new(limit);
    let token = CancellationToken::default();
    assert!(matches!(
        read_selected_vtu_frame_admitted(
            &path,
            0,
            1,
            &budget,
            Resources {
                memory: limit.memory + 1,
                disk: 0,
                ..Resources::default()
            },
            &token
        ),
        Err(SeriesError::Resource(ResourceError::TooLarge))
    ));
    let frame = read_selected_vtu_frame_admitted(&path, 0, 1, &budget, limit, &token).unwrap();
    assert_eq!(budget.used(), limit);
    assert!(matches!(
        read_selected_vtu_frame_admitted(&path, 0, 1, &budget, limit, &token),
        Err(SeriesError::Resource(ResourceError::Busy))
    ));
    assert_eq!(frame.selected.frame_files_opened, 1);
    drop(frame);
    assert_eq!(budget.used(), Resources::default());
    token.cancel();
    assert!(matches!(
        read_selected_vtu_frame_admitted(&path, 0, 1, &budget, limit, &token),
        Err(SeriesError::Resource(ResourceError::Cancelled))
    ));
    assert_eq!(budget.used(), Resources::default());
}
