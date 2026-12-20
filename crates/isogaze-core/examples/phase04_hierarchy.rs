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

fn catalog_for_index(path: &str, index_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    MultiblockCatalog::open(path)?.write_disposable_index(path, index_path)?;
    Ok(())
}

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
        if catalog.block_count() != count
            || catalog.block(last).map(|b| b.indices) != Some(target.to_vec())
        {
            return Err("catalog mismatch".into());
        }
        println!("open,{count},{trial},{elapsed},{}", catalog.block_count());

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
        if !stats.used_cache || idx_catalog.block_count() != count {
            return Err("disposable index reload failed".into());
        }
        println!(
            "open_indexed,{count},{trial},{elapsed},{}",
            idx_catalog.block_count()
        );

        // Lazy page expansion of the last parent group (100 rows).
        let start = Instant::now();
        let page = catalog
            .children_page(&[last / 1000], 0, 100)
            .ok_or("parent group missing")?;
        let elapsed = start.elapsed().as_micros();
        println!("expand_page,{count},{trial},{elapsed},{}", page.items.len());

        // Alternate order to reduce cache and time drift bias.
        for indexed in if trial % 2 == 0 {
            [true, false]
        } else {
            [false, true]
        } {
            let start = Instant::now();
            for _ in 0..1000 {
                let entry = if indexed {
                    catalog.lookup_block(&target)
                } else {
                    catalog.lookup_block_linear(&target)
                }
                .ok_or("lookup failed")?;
                if entry.indices != target {
                    return Err("lookup returned wrong block".into());
                }
                std::hint::black_box(entry);
            }
            println!(
                "lookup_{}_1000,{count},{trial},{},1000",
                if indexed { "indexed" } else { "linear" },
                start.elapsed().as_micros()
            );
        }
        for indexed in if trial % 2 == 0 {
            [true, false]
        } else {
            [false, true]
        } {
            let start = Instant::now();
            let read = if indexed {
                catalog.read_block_with_stats(&target, 1, None)?
            } else {
                catalog.read_block_unindexed_with_stats(
                    &target,
                    1,
                    None,
                    &CancellationToken::default(),
                )?
            };
            let elapsed = start.elapsed().as_micros();
            if read.dataset.points.len() != 8 || read.files_opened != 1 {
                return Err("selected block mismatch".into());
            }
            println!(
                "{},{count},{trial},{elapsed},{}",
                if indexed {
                    "select"
                } else {
                    "select_unindexed"
                },
                read.dataset.points.len()
            );
        }
    }
    let _ = remove_disposable_index(&index_path);
    // Matched end to end: cold manifest -> select the last leaf -> decode it. The baseline parses the
    // XML and scans linearly; the indexed path loads the disposable index and uses O(1) lookup.
    // Order alternates per trial; both paths verify the same decoded leaf.
    catalog_for_index(path, &index_path)?;
    for trial in 0..trials {
        for indexed in if trial % 2 == 0 {
            [true, false]
        } else {
            [false, true]
        } {
            let start = Instant::now();
            let read = if indexed {
                let (catalog, stats) = MultiblockCatalog::open_with_disposable_index(
                    path,
                    &index_path,
                    DISPOSABLE_INDEX_VERSION,
                    &CancellationToken::default(),
                )?;
                if !stats.used_cache {
                    return Err("index not used".into());
                }
                catalog.read_block_with_stats(&target, 1, None)?
            } else {
                MultiblockCatalog::open(path)?.read_block_unindexed_with_stats(
                    &target,
                    1,
                    None,
                    &CancellationToken::default(),
                )?
            };
            let elapsed = start.elapsed().as_micros();
            if read.dataset.points.len() != 8 || read.files_opened != 1 {
                return Err("end to end selected block mismatch".into());
            }
            println!(
                "{},{count},{trial},{elapsed},{}",
                if indexed {
                    "e2e_indexed"
                } else {
                    "e2e_unindexed"
                },
                read.dataset.points.len()
            );
        }
    }
    catalog_for_index(path, &index_path)?;
    for trial in 0..trials {
        let token = CancellationToken::default();
        let worker_token = token.clone();
        let (manifest, index) = (path.to_string(), index_path.clone());
        let worker = thread::spawn(move || {
            MultiblockCatalog::open_with_disposable_index(
                manifest,
                index,
                DISPOSABLE_INDEX_VERSION,
                &worker_token,
            )
            .map(|_| ())
        });
        thread::sleep(Duration::from_micros(1500));
        let start = Instant::now();
        token.cancel();
        let result = worker.join().map_err(|_| "worker panic")?;
        let elapsed = start.elapsed().as_micros();
        let outcome = match result {
            Err(MultiblockError::Cancelled) => "cancelled",
            Ok(()) => "finished_first",
            Err(other) => return Err(format!("unexpected {other}").into()),
        };
        println!("cancel_indexed_open,{count},{trial},{elapsed},{outcome}");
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
