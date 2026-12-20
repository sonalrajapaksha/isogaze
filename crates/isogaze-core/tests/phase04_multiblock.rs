use isogaze_core::{
    Association,
    graph::CancellationToken,
    resources::{Budget, ResourceError, Resources},
    vtk_multiblock::{
        DISPOSABLE_INDEX_VERSION, MultiblockCatalog, MultiblockError,
        inspect_disposable_index_header, remove_disposable_index,
    },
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
    assert_eq!(catalog.block_count(), 2);
    assert_eq!(
        catalog.manifest_bytes_read,
        fs::metadata(&manifest).unwrap().len()
    );
    assert_eq!(catalog.block(1).unwrap().indices, [2, 5]);
    assert_eq!(
        catalog.lookup_block(&[2, 5]),
        catalog.lookup_block_linear(&[2, 5])
    );

    let root_page = catalog.children_page(&[], 0, 10).unwrap();
    assert_eq!(root_page.total, 2);
    assert!(root_page.items[0].is_leaf);
    assert!(!root_page.items[1].is_leaf);
    assert_eq!(root_page.items[1].subtree_leaf_count, 1);

    let group_page = catalog.children_page(&[2], 0, 10).unwrap();
    assert_eq!(group_page.total, 1);
    assert_eq!(group_page.items[0].indices, vec![2, 5]);

    let exact_search = catalog.search_leaves_page("2/5", 0, 10);
    assert_eq!(exact_search.total, 1);
    assert_eq!(exact_search.items, vec![1]);
    let name_search = catalog.search_leaves_page("CUBE", 0, 10);
    assert_eq!(name_search.total, 1);
    assert_eq!(name_search.items, vec![1]);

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
fn disposable_index_accelerates_reload_and_invalidates_on_version_or_source_change() {
    let dir = std::env::temp_dir().join(format!(
        "isogaze-vtm-idx-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let manifest = dir.join("mesh.vtm");
    let index = dir.join("mesh.vtm.igidx");
    let original_xml = r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><Block index="0"><DataSet index="0" name="a" file="cube.vtu"/><DataSet index="1" name="b" file="cube.vtu"/></Block><Block index="1"><DataSet index="0" name="c" file="cube.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#;
    fs::write(&manifest, original_xml).unwrap();

    let catalog = MultiblockCatalog::open(&manifest).unwrap();
    let written = catalog.write_disposable_index(&manifest, &index).unwrap();
    assert!(written > 0);
    assert_eq!(
        inspect_disposable_index_header(&index).unwrap(),
        Some((DISPOSABLE_INDEX_VERSION, original_xml.len() as u64, 3))
    );

    let (reloaded, stats) = MultiblockCatalog::open_with_disposable_index(
        &manifest,
        &index,
        DISPOSABLE_INDEX_VERSION,
        &CancellationToken::default(),
    )
    .unwrap();
    assert!(stats.used_cache);
    assert_eq!(stats.index_bytes_read, written);
    assert_eq!(
        reloaded.blocks().collect::<Vec<_>>(),
        catalog.blocks().collect::<Vec<_>>()
    );
    assert_eq!(
        reloaded.children_page(&[0], 1, 1).unwrap().items[0].indices,
        vec![0, 1]
    );

    let (fallback, stats) = MultiblockCatalog::open_with_disposable_index(
        &manifest,
        &index,
        DISPOSABLE_INDEX_VERSION + 1,
        &CancellationToken::default(),
    )
    .unwrap();
    assert!(!stats.used_cache);
    assert_eq!(fallback.block_count(), 3);

    remove_disposable_index(&index).unwrap();
    assert!(!index.exists());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), original_xml);

    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    fs::copy(fixture, dir.join("cube.vtu")).unwrap();
    let budget = Budget::new(Resources {
        memory: 64 * 1024,
        disk: 0,
        ..Resources::default()
    });
    let admitted = MultiblockCatalog::open_admitted(
        &manifest,
        &budget,
        16 * 1024,
        &CancellationToken::default(),
    )
    .unwrap();
    assert_eq!(budget.used().memory, 16 * 1024);
    let block = admitted
        .catalog
        .read_block_admitted(
            &[1, 0],
            1,
            None,
            &budget,
            Resources {
                memory: 32 * 1024,
                disk: 0,
                ..Resources::default()
            },
            &CancellationToken::default(),
        )
        .unwrap();
    assert_eq!(budget.used().memory, 48 * 1024);
    assert_eq!(block.selected.dataset.points.len(), 8);
    assert!(matches!(
        admitted.catalog.read_block_admitted(
            &[0, 0],
            1,
            None,
            &budget,
            Resources {
                memory: 32 * 1024,
                disk: 0,
                ..Resources::default()
            },
            &CancellationToken::default()
        ),
        Err(MultiblockError::Resource(ResourceError::Busy))
    ));
    drop(block);
    drop(admitted);
    assert_eq!(budget.used(), Resources::default());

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

#[test]
fn null_dataset_entries_are_skipped_without_relaxing_index_rules() {
    let dir = std::env::temp_dir().join(format!("isogaze-vtm-null-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    fs::copy(fixture, dir.join("cube.vtu")).unwrap();
    let write = |name: &str, body: &str| {
        let path = dir.join(name);
        fs::write(
            &path,
            format!(r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet>{body}</vtkMultiBlockDataSet></VTKFile>"#),
        )
        .unwrap();
        path
    };
    let authority = SourceGeneration::default();

    let valid = write(
        "valid.vtm",
        r#"<Block index="0"><DataSet index="0" name="wall" file="cube.vtu"/><DataSet index="3" name="outlet"/></Block>"#,
    );
    let catalog = MultiblockCatalog::open_current(&valid, &authority).unwrap();
    assert_eq!(catalog.block_count(), 1);
    assert_eq!(catalog.block(0).unwrap().indices, [0, 0]);
    assert!(catalog.lookup_block(&[0, 3]).is_none());
    assert!(catalog.read_block_current(&[0, 0], None).is_ok());

    let duplicate = write(
        "duplicate.vtm",
        r#"<DataSet index="1" file="cube.vtu"/><DataSet index="1" name="empty"/>"#,
    );
    assert!(matches!(
        MultiblockCatalog::open_current(&duplicate, &authority),
        Err(MultiblockError::Unsupported(_))
    ));

    let empty_file = write("empty.vtm", r#"<DataSet index="0" file=""/>"#);
    assert!(MultiblockCatalog::open_current(&empty_file, &authority).is_err());

    fs::remove_dir_all(dir).unwrap();
}
