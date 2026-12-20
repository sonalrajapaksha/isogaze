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
