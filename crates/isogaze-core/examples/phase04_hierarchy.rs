//! B02/B09 hierarchy smoke probe for tools/phase04_hierarchy_bench.py.
use isogaze_core::{
    graph::CancellationToken,
    publication::PublicationSink,
    vtk_multiblock::{MultiblockCatalog, MultiblockError, read_and_publish_block},
    vtk_xml::read_vtu_ascii,
};
use std::{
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
    for trial in 0..trials {
        let start = Instant::now();
        let catalog = MultiblockCatalog::open(path)?;
        let elapsed = start.elapsed().as_micros();
        if catalog.blocks.len() != count
            || catalog.blocks[last].indices != [last / 1000, last % 1000]
        {
            return Err("catalog mismatch".into());
        }
        println!("open,{count},{trial},{elapsed},{}", catalog.blocks.len());
        let start = Instant::now();
        let dataset = catalog.read_block(&[last / 1000, last % 1000], 1, None)?;
        let elapsed = start.elapsed().as_micros();
        if dataset.points.len() != 8 {
            return Err("selected block mismatch".into());
        }
        println!("select,{count},{trial},{elapsed},{}", dataset.points.len());
    }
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
        let fixture = std::path::Path::new(path)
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
                read_and_publish_block(
                    path,
                    &[last / 1000, last % 1000],
                    2,
                    None,
                    &worker_sink,
                    &worker_ticket,
                )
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
