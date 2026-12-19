use isogaze_core::{
    Association,
    graph::CancellationToken,
    vtk_multiblock::{MultiblockCatalog, MultiblockError},
    vtk_series::SourceGeneration,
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
    let authority = SourceGeneration::default();
    let catalog = MultiblockCatalog::open_current(&manifest, &authority).unwrap();
    assert_eq!(catalog.blocks.len(), 2);
    assert_eq!(
        catalog.manifest_bytes_read,
        fs::metadata(&manifest).unwrap().len()
    );
    assert_eq!(catalog.blocks[1].indices, [2, 5]);
    let projection = [(Association::Cell, "pressure".to_owned())];
    let selected = catalog
        .read_block_with_stats(&[2, 5], 7, Some(&projection))
        .unwrap();
    assert_eq!(selected.files_opened, 1);
    assert_eq!(
        selected.bytes_read,
        fs::metadata(dir.join("cube.vtu")).unwrap().len()
    );
    let dataset = selected.dataset;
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
    let first = catalog
        .read_block_current(&[2, 5], Some(&projection))
        .unwrap();
    assert_eq!(first.source_generation, authority.current());
    authority.invalidate().unwrap();
    assert!(matches!(
        catalog.read_block_current(&[2, 5], None),
        Err(MultiblockError::Generation(_))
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

#[test]
fn cancelled_hierarchical_load_keeps_committed_output() {
    use isogaze_core::{
        publication::PublicationSink,
        vtk_multiblock::{MultiblockPublicationError, read_and_publish_block},
        vtk_xml::read_vtu_ascii,
    };
    use std::{
        io::{BufWriter, Write},
        sync::{Arc, Barrier},
        thread,
        time::Duration,
    };
    let dir = std::env::temp_dir().join(format!(
        "isogaze-cancel-vtm-{}-{:?}",
        std::process::id(),
        thread::current().id()
    ));
    fs::create_dir(&dir).unwrap();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    fs::copy(&fixture, dir.join("cube.vtu")).unwrap();
    let manifest = dir.join("mesh.vtm");
    let mut file = BufWriter::new(fs::File::create(&manifest).unwrap());
    write!(
        file,
        "<VTKFile type=\"vtkMultiBlockDataSet\"><vtkMultiBlockDataSet><Block index=\"0\">"
    )
    .unwrap();
    for i in 0..160_000 {
        write!(file, "<DataSet index=\"{i}\" file=\"cube.vtu\"/>").unwrap();
    }
    write!(file, "</Block></vtkMultiBlockDataSet></VTKFile>").unwrap();
    drop(file);
    let sink = Arc::new(PublicationSink::new());
    let prior = read_vtu_ascii(&fixture, 1).unwrap();
    let first = sink.begin_revision(1, 11).unwrap();
    sink.try_publish(1, 11, first.cancellation(), prior.clone())
        .unwrap();
    let next = sink.begin_revision(2, 22).unwrap();
    let worker_ticket = next.clone();
    let worker_sink = Arc::clone(&sink);
    let ready = Arc::new(Barrier::new(2));
    let worker_ready = Arc::clone(&ready);
    let worker = thread::spawn(move || {
        worker_ready.wait();
        read_and_publish_block(
            manifest,
            &[0, 159_999],
            2,
            None,
            &worker_sink,
            &worker_ticket,
        )
    });
    ready.wait();
    thread::sleep(Duration::from_millis(1));
    next.cancel();
    assert!(matches!(
        worker.join().unwrap(),
        Err(MultiblockPublicationError::Read(MultiblockError::Cancelled))
            | Err(MultiblockPublicationError::Publication(_))
    ));
    let saved = sink.snapshot().unwrap().unwrap();
    assert_eq!(saved.revision, 1);
    assert_eq!(*saved.output, prior);
    fs::remove_dir_all(dir).unwrap();
}
