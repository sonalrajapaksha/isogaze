//! B02/B09 hierarchy probe for tools/phase04_hierarchy_bench.py.
use isogaze_core::{
    graph::CancellationToken,
    publication::PublicationSink,
    vtk_multiblock::{
        DISPOSABLE_INDEX_VERSION, MultiblockCatalog, MultiblockError, read_and_publish_block,
        remove_disposable_index,
    },
    vtk_xml::read_vtu_ascii,
};
use std::{
    path::Path,
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let path = &args[1];
    let count: usize = args[2].parse()?;
    let trials: usize = args[3].parse()?;
    let last = count.checked_sub(1).ok_or("empty hierarchy")?;
    let target = [last / 1000, last % 1000];
    let index_path = Path::new(path).with_extension("vtm.igidx");

    let mut built_index = false;
    for trial in 0..trials {
        let start = Instant::now();
        let catalog = MultiblockCatalog::open(path)?;
        let elapsed = start.elapsed().as_micros();
        if catalog.blocks.len() != count || catalog.blocks[last].indices != target {
            return Err("catalog mismatch".into());
        }
        println!("open,{count},{trial},{elapsed},{}", catalog.blocks.len());

        if !built_index {
            catalog.write_disposable_index(path, &index_path)?;
            built_index = true;
        }
        let start = Instant::now();
        let (idx_catalog, stats) = MultiblockCatalog::open_with_disposable_index(
            path,
            &index_path,
            DISPOSABLE_INDEX_VERSION,
            &CancellationToken::default(),
        )?;
        let elapsed = start.elapsed().as_micros();
        if !stats.used_cache || idx_catalog.blocks.len() != count {
            return Err("disposable index reload failed".into());
        }
        println!(
            "open_indexed,{count},{trial},{elapsed},{}",
            idx_catalog.blocks.len()
        );

        // Lazy page expansion of the last parent group (100 rows).
        let start = Instant::now();
        let page = catalog
            .children_page(&[last / 1000], 0, 100)
            .ok_or("parent group missing")?;
        let elapsed = start.elapsed().as_micros();
        println!("expand_page,{count},{trial},{elapsed},{}", page.items.len());

        // Pure indexed O(1) lookup vs unindexed O(N) linear scan baseline (1000 repeats for resolution).
        let start = Instant::now();
        for _ in 0..1000 {
            let entry = catalog
                .lookup_block(&target)
                .ok_or("indexed lookup failed")?;
            std::hint::black_box(entry);
        }
        let elapsed = start.elapsed().as_micros();
        println!("lookup_indexed_1000,{count},{trial},{elapsed},1000");

        let start = Instant::now();
        for _ in 0..1000 {
            let entry = catalog
                .lookup_block_linear(&target)
                .ok_or("linear lookup failed")?;
            std::hint::black_box(entry);
        }
        let elapsed = start.elapsed().as_micros();
        println!("lookup_linear_1000,{count},{trial},{elapsed},1000");

        // Full selected-leaf read: indexed vs unindexed matched comparison.
        let start = Instant::now();
        let dataset = catalog.read_block(&target, 1, None)?;
        let elapsed = start.elapsed().as_micros();
        if dataset.points.len() != 8 {
            return Err("selected block mismatch".into());
        }
        println!("select,{count},{trial},{elapsed},{}", dataset.points.len());

        let start = Instant::now();
        let unindexed = catalog.read_block_unindexed_with_stats(
            &target,
            1,
            None,
            &CancellationToken::default(),
        )?;
        let elapsed = start.elapsed().as_micros();
        if unindexed.dataset.points.len() != 8 {
            return Err("unindexed selected block mismatch".into());
        }
        println!(
            "select_unindexed,{count},{trial},{elapsed},{}",
            unindexed.dataset.points.len()
        );
    }
    let _ = remove_disposable_index(&index_path);

    for trial in 0..if count >= 160_000 { trials } else { 0 } {
        let barrier = Arc::new(Barrier::new(2));
        let ready = Arc::clone(&barrier);
        let token = CancellationToken::default();
        let worker_token = token.clone();
        let path = path.clone();
        let worker = thread::spawn(move || {
            ready.wait();
            MultiblockCatalog::open_cancellable(path, &worker_token)
        });
        barrier.wait();
        thread::sleep(Duration::from_millis(1));
        let start = Instant::now();
        token.cancel();
        let result = worker.join().map_err(|_| "worker panic")?;
        let elapsed = start.elapsed().as_micros();
        if !matches!(result, Err(MultiblockError::Cancelled)) {
            return Err("cancel did not stop catalog".into());
        }
        println!("cancel,{count},{trial},{elapsed},0");
    }
    if count >= 160_000 {
        let fixture = Path::new(path)
            .parent()
            .ok_or("missing parent")?
            .join("selected.vtu");
        let prior = read_vtu_ascii(fixture, 1)?;
        let sink = Arc::new(PublicationSink::new());
        let ticket = sink.begin_revision(1, 1)?;
        sink.try_publish(1, 1, ticket.cancellation(), prior.clone())?;
        for trial in 0..trials {
            let ticket = sink.begin_revision(trial as u64 + 2, trial as u64 + 2)?;
            let worker_ticket = ticket.clone();
            let worker_sink = Arc::clone(&sink);
            let barrier = Arc::new(Barrier::new(2));
            let ready = Arc::clone(&barrier);
            let path = path.clone();
            let worker = thread::spawn(move || {
                ready.wait();
                read_and_publish_block(path, &target, 2, None, &worker_sink, &worker_ticket)
            });
            barrier.wait();
            thread::sleep(Duration::from_millis(1));
            let start = Instant::now();
            ticket.cancel();
            let result = worker.join().map_err(|_| "worker panic")?;
            let elapsed = start.elapsed().as_micros();
            let snapshot = sink.snapshot()?.ok_or("prior output missing")?;
            if result.is_ok() || snapshot.revision != 1 || *snapshot.output != prior {
                return Err("cancel changed prior output".into());
            }
            println!(
                "cancel_publish,{count},{trial},{elapsed},{}",
                snapshot.revision
            );
        }
    }
    Ok(())
}
