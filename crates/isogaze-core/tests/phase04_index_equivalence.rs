use isogaze_core::{
    graph::CancellationToken,
    vtk_multiblock::{DISPOSABLE_INDEX_VERSION, MultiblockCatalog},
};
use std::{fs, path::PathBuf};

fn fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("isogaze-idx-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let xml = r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet>
<DataSet index="7" name="seven &amp; co" file="a.vtu"/>
<Block index="3" name="mixed"><DataSet index="9" file="b.vtu"/><Block index="1"><DataSet index="40" name="Deep Leaf" file="sub/c.vtu"/></Block><DataSet index="2" file="d.vtu"/></Block>
<Block index="0"/>
<DataSet index="1" file="e.vtu"/>
<Block index="18446744073709" name="huge"><DataSet index="5" file="f.vtu"/></Block>
</vtkMultiBlockDataSet></VTKFile>"#;
    let manifest = dir.join("m.vtm");
    fs::write(&manifest, xml).unwrap();
    (dir.clone(), manifest, dir.join("m.igidx"))
}

fn open_both(name: &str) -> (PathBuf, PathBuf, MultiblockCatalog, MultiblockCatalog) {
    let (dir, manifest, index) = fixture(name);
    let parsed = MultiblockCatalog::open(&manifest).unwrap();
    parsed.write_disposable_index(&manifest, &index).unwrap();
    let (packed, stats) = MultiblockCatalog::open_with_disposable_index(
        &manifest,
        &index,
        DISPOSABLE_INDEX_VERSION,
        &CancellationToken::default(),
    )
    .unwrap();
    assert!(stats.used_cache);
    (dir, index, parsed, packed)
}

#[test]
fn packed_catalog_matches_parsed_catalog_for_every_query() {
    let (dir, _, parsed, packed) = open_both("equiv");
    assert_eq!(parsed.block_count(), 6);
    assert_eq!(parsed.node_count(), packed.node_count());
    assert_eq!(parsed.root_child_count(), packed.root_child_count());
    assert_eq!(
        parsed.blocks().collect::<Vec<_>>(),
        packed.blocks().collect::<Vec<_>>()
    );
    let mut groups: Vec<Vec<usize>> =
        vec![vec![], vec![3], vec![3, 1], vec![0], vec![18446744073709]];
    groups.push(vec![9]);
    groups.push(vec![7]);
    for group in &groups {
        assert_eq!(
            parsed.children_count(group),
            packed.children_count(group),
            "{group:?}"
        );
        assert_eq!(
            parsed.children_page(group, 0, 10),
            packed.children_page(group, 0, 10),
            "{group:?}"
        );
        assert_eq!(
            parsed.children_page(group, 1, 1),
            packed.children_page(group, 1, 1)
        );
    }
    let mut paths: Vec<Vec<usize>> = parsed.blocks().map(|b| b.indices).collect();
    paths.extend([
        vec![],
        vec![8],
        vec![3, 3],
        vec![3, 1, 41],
        vec![3, 1],
        vec![7, 1],
        vec![0, 0],
    ]);
    for path in &paths {
        assert_eq!(
            parsed.lookup_block(path),
            packed.lookup_block(path),
            "{path:?}"
        );
    }
    for query in [
        "",
        "seven",
        "DEEP",
        "c.vtu",
        ".vtu",
        "3",
        "3/1",
        "3,1,40",
        "3/2",
        "18446744073709",
        "nothing",
    ] {
        for (offset, limit) in [(0, 100), (1, 2), (10, 5), (0, 0)] {
            assert_eq!(
                parsed.search_leaves_page(query, offset, limit),
                packed.search_leaves_page(query, offset, limit),
                "{query:?} {offset} {limit}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn damaged_or_truncated_index_falls_back_to_parsing() {
    let (dir, index, parsed, _) = open_both("damage");
    let manifest = dir.join("m.vtm");
    let good = fs::read(&index).unwrap();
    let reopen = |bytes: &[u8]| {
        fs::write(&index, bytes).unwrap();
        MultiblockCatalog::open_with_disposable_index(
            &manifest,
            &index,
            DISPOSABLE_INDEX_VERSION,
            &CancellationToken::default(),
        )
        .unwrap()
    };
    for cut in [0, 10, 59, 60, good.len() / 2, good.len() - 1] {
        let (catalog, stats) = reopen(&good[..cut]);
        assert!(!stats.used_cache, "truncated to {cut}");
        assert_eq!(
            catalog.blocks().collect::<Vec<_>>(),
            parsed.blocks().collect::<Vec<_>>()
        );
    }
    for at in [8, 20, 40, 60, good.len() / 2, good.len() - 1] {
        let mut bad = good.clone();
        bad[at] ^= 0x55;
        let (catalog, stats) = reopen(&bad);
        assert!(!stats.used_cache, "flipped byte {at}");
        assert_eq!(catalog.block_count(), 6);
    }
    let (_, stats) = reopen(&good);
    assert!(stats.used_cache);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn header_counts_larger_than_the_payload_are_rejected_without_allocating() {
    let (dir, index, _, _) = open_both("counts");
    let manifest = dir.join("m.vtm");
    let good = fs::read(&index).unwrap();
    for (at, value) in [
        (36, u64::MAX / 40),
        (44, u64::MAX / 40),
        (36, 1 << 40),
        (44, 1 << 40),
    ] {
        let mut bad = good.clone();
        bad[at..at + 8].copy_from_slice(&value.to_le_bytes());
        fs::write(&index, &bad).unwrap();
        let (_, stats) = MultiblockCatalog::open_with_disposable_index(
            &manifest,
            &index,
            DISPOSABLE_INDEX_VERSION,
            &CancellationToken::default(),
        )
        .unwrap();
        assert!(!stats.used_cache, "count at {at} = {value}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cancelled_token_stops_index_loading() {
    let (dir, index, _, _) = open_both("cancel");
    let manifest = dir.join("m.vtm");
    let token = CancellationToken::default();
    token.cancel();
    let result = MultiblockCatalog::open_with_disposable_index(
        &manifest,
        &index,
        DISPOSABLE_INDEX_VERSION,
        &token,
    );
    assert!(matches!(
        result,
        Err(isogaze_core::vtk_multiblock::MultiblockError::Cancelled)
    ));
    fs::remove_dir_all(dir).unwrap();
}

mod persistent {
    use super::fixture;
    use isogaze_core::{
        graph::CancellationToken,
        multiblock_cache::{INDEX_CACHE_DIR_ENV, MAX_CACHE_ENTRIES, index_path_for},
        vtk_multiblock::{MultiblockCatalog, PersistentOpen},
    };
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::OnceLock,
    };

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cache() -> &'static PathBuf {
        static CACHE: OnceLock<PathBuf> = OnceLock::new();
        CACHE.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("isogaze-cache-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            unsafe { std::env::set_var(INDEX_CACHE_DIR_ENV, &dir) };
            dir
        })
    }

    fn open(manifest: &Path) -> (MultiblockCatalog, PersistentOpen) {
        cache();
        MultiblockCatalog::open_with_persistent_index(manifest, &CancellationToken::default())
            .unwrap()
    }

    #[test]
    fn first_open_writes_private_cache_reopen_loads_and_stale_or_corrupt_is_rebuilt() {
        let _serial = serial();
        let (dir, manifest, _) = fixture("persist");
        let (first, outcome) = open(&manifest);
        assert!(!outcome.loaded && outcome.written);
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            1,
            "source directory must stay untouched"
        );
        let (second, outcome) = open(&manifest);
        assert!(outcome.loaded && !outcome.written);
        assert_eq!(
            first.blocks().collect::<Vec<_>>(),
            second.blocks().collect::<Vec<_>>()
        );

        let index = index_path_for(&manifest).unwrap();
        let mut bytes = fs::read(&index).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xff;
        fs::write(&index, &bytes).unwrap();
        let (_, outcome) = open(&manifest);
        assert!(!outcome.loaded && outcome.written);
        assert!(open(&manifest).1.loaded);

        let xml = fs::read_to_string(&manifest).unwrap();
        fs::write(&manifest, xml.replace("e.vtu", "ee.vtu")).unwrap();
        let (changed, outcome) = open(&manifest);
        assert!(!outcome.loaded && outcome.written);
        assert!(changed.blocks().any(|b| b.file == "ee.vtu"));
        let (reloaded, outcome) = open(&manifest);
        assert!(outcome.loaded);
        assert!(reloaded.blocks().any(|b| b.file == "ee.vtu"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn foreign_file_at_the_index_path_is_preserved_and_open_still_works() {
        let _serial = serial();
        let (dir, manifest, _) = fixture("collide");
        cache();
        let index = index_path_for(&manifest).unwrap();
        fs::create_dir_all(index.parent().unwrap()).unwrap();
        fs::write(&index, b"user data").unwrap();
        let (catalog, outcome) = open(&manifest);
        assert!(!outcome.loaded && !outcome.written);
        assert_eq!(catalog.block_count(), 6);
        assert_eq!(fs::read(&index).unwrap(), b"user data");
        fs::remove_file(&index).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unusable_cache_location_falls_back_to_unindexed_open() {
        let _serial = serial();
        let (dir, manifest, _) = fixture("nocache");
        let blocked = dir.join("blocked");
        fs::write(&blocked, b"file").unwrap();
        let sub = blocked.join("sub");
        unsafe { std::env::set_var(INDEX_CACHE_DIR_ENV, &sub) };
        let result =
            MultiblockCatalog::open_with_persistent_index(&manifest, &CancellationToken::default());
        unsafe { std::env::set_var(INDEX_CACHE_DIR_ENV, cache()) };
        let (catalog, outcome) = result.unwrap();
        assert!(!outcome.loaded && !outcome.written);
        assert_eq!(catalog.block_count(), 6);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cache_is_bounded_by_entry_count() {
        let _serial = serial();
        let mut dirs = Vec::new();
        for i in 0..MAX_CACHE_ENTRIES + 6 {
            let (dir, manifest, _) = fixture(&format!("bound{i}"));
            assert!(open(&manifest).1.written);
            dirs.push(dir);
        }
        let entries = fs::read_dir(cache())
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "igidx"))
            .count();
        assert!(entries <= MAX_CACHE_ENTRIES, "{entries}");
        for dir in dirs {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn concurrent_opens_build_the_index_once() {
        let _serial = serial();
        let (dir, manifest, _) = fixture("concurrent");
        cache();
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let manifest = manifest.clone();
                std::thread::spawn(move || open(&manifest).1)
            })
            .collect();
        let outcomes: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(outcomes.iter().filter(|o| o.written).count(), 1);
        assert_eq!(outcomes.iter().filter(|o| o.loaded).count(), 5);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn existing_cache_directory_keeps_its_mode_and_foreign_files_survive_pruning() {
        let _serial = serial();
        use std::os::unix::fs::PermissionsExt;
        let own = std::env::temp_dir().join(format!("isogaze-own-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&own);
        fs::create_dir(&own).unwrap();
        fs::set_permissions(&own, fs::Permissions::from_mode(0o755)).unwrap();
        let foreign = [
            "report.igidx",
            "notes.tmp-1",
            "0123456789abcdef0123456789abcdef.igidx",
            "0123456789abcdef0123456789abcdef.txt",
        ];
        for name in foreign {
            fs::write(own.join(name), b"user").unwrap();
        }
        let (dir, manifest, _) = fixture("ownership");
        unsafe { std::env::set_var(INDEX_CACHE_DIR_ENV, &own) };
        let mut survivors = Vec::new();
        for i in 0..MAX_CACHE_ENTRIES + 3 {
            let (d, m, _) = fixture(&format!("own{i}"));
            let result =
                MultiblockCatalog::open_with_persistent_index(&m, &CancellationToken::default());
            survivors.push(d);
            assert!(result.unwrap().1.written);
        }
        let result =
            MultiblockCatalog::open_with_persistent_index(&manifest, &CancellationToken::default());
        unsafe { std::env::set_var(INDEX_CACHE_DIR_ENV, cache()) };
        assert!(result.unwrap().1.written);
        assert_eq!(
            fs::metadata(&own).unwrap().permissions().mode() & 0o777,
            0o755
        );
        for name in foreign {
            assert_eq!(fs::read(own.join(name)).unwrap(), b"user", "{name}");
        }
        fs::remove_dir_all(own).unwrap();
        fs::remove_dir_all(dir).unwrap();
        for d in survivors {
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_cache_entry_is_neither_read_nor_replaced() {
        let _serial = serial();
        let (dir, manifest, _) = fixture("symlink");
        cache();
        let (_, first) = open(&manifest);
        assert!(first.written);
        let index = index_path_for(&manifest).unwrap();
        let target = dir.join("moved.igidx");
        fs::rename(&index, &target).unwrap();
        std::os::unix::fs::symlink(&target, &index).unwrap();
        let before = fs::read(&target).unwrap();
        let (catalog, outcome) = open(&manifest);
        assert!(!outcome.loaded && !outcome.written);
        assert_eq!(catalog.block_count(), 6);
        assert_eq!(fs::read(&target).unwrap(), before);
        assert!(
            fs::symlink_metadata(&index)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        fs::remove_file(&index).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
