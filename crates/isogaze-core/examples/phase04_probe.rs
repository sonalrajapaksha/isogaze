//! Process-isolated probes for tools/phase04_gate_bench.py.
use isogaze_core::{
    catalog::catalog_vtu_ascii,
    graph::CancellationToken,
    publication::PublicationSink,
    resources::{
        Budget, ContainmentMode, ContainmentPolicy, MemoryPolicy, ResourceError, Resources,
        SpillFile, StreamError, SupervisedOutcome, host_memory_snapshot, process_memory_usage,
        stream_file_range, stream_file_range_with_fault_limit, supervise_adapter_with_policy,
    },
    vtk_bounds::{
        BoundsError, catalog_vtu_ascii_with_bounds, catalog_vtu_ascii_with_bounds_admitted,
        catalog_vtu_ascii_with_bounds_cancellable,
    },
    vtk_multiblock::{MultiblockCatalog, MultiblockError},
    vtk_xml::read_vtu_ascii,
};
use std::{
    fs::File,
    path::Path,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let start = Instant::now();
    match args.get(1).map(String::as_str) {
        Some("catalog") => {
            let catalog = catalog_vtu_ascii(&args[2])?;
            let expected: usize = args[3].parse()?;
            if catalog.number_of_points != expected || catalog.number_of_cells != 0 {
                return Err("catalog mismatch".into());
            }
            println!(
                "{},{}",
                start.elapsed().as_micros(),
                catalog.number_of_points
            );
        }
        Some("bounds") => {
            let expected: usize = args[3].parse()?;
            let (catalog, bounds) = catalog_vtu_ascii_with_bounds(&args[2])?;
            if catalog.number_of_points != expected || bounds != Some([[0.0, 0.0]; 3]) {
                return Err("bounds mismatch".into());
            }
            println!(
                "{},{},0|0|0|0|0|0",
                start.elapsed().as_micros(),
                catalog.number_of_points
            );
        }
        Some("bounds_varied") => {
            let expected: usize = args[3].parse()?;
            let exp_xmin: f64 = args[4].parse()?;
            let exp_xmax: f64 = args[5].parse()?;
            let exp_ymin: f64 = args[6].parse()?;
            let exp_ymax: f64 = args[7].parse()?;
            let exp_zmin: f64 = args[8].parse()?;
            let exp_zmax: f64 = args[9].parse()?;
            let budget = Budget::new(Resources {
                memory: 8 * 1024 * 1024,
                disk: 0,
                ..Resources::default()
            });
            let (catalog, bounds) = catalog_vtu_ascii_with_bounds_admitted(
                &args[2],
                &budget,
                &CancellationToken::default(),
            )?;
            let b = bounds.ok_or("missing bounds")?;
            let tol = 1e-6;
            if catalog.number_of_points != expected
                || (b[0][0] - exp_xmin).abs() > tol
                || (b[0][1] - exp_xmax).abs() > tol
                || (b[1][0] - exp_ymin).abs() > tol
                || (b[1][1] - exp_ymax).abs() > tol
                || (b[2][0] - exp_zmin).abs() > tol
                || (b[2][1] - exp_zmax).abs() > tol
                || budget.used().memory != 0
            {
                return Err(format!("varied bounds mismatch: got {b:?}").into());
            }
            println!(
                "{},{},{:.4}|{:.4}|{:.4}|{:.4}|{:.4}|{:.4}",
                start.elapsed().as_micros(),
                catalog.number_of_points,
                b[0][0],
                b[0][1],
                b[1][0],
                b[1][1],
                b[2][0],
                b[2][1],
            );
        }
        Some("b03_scientific") => {
            let expected: usize = args[3].parse()?;
            let host = host_memory_snapshot()?;
            if !host.unified_memory {
                return Err("unified memory required".into());
            }
            let policy = MemoryPolicy::default().compute_budgets(&host, None);
            let cap = policy
                .combined_unified_cap_bytes
                .ok_or("unified memory required")?;
            let refusal_budget = Budget::new(Resources {
                memory: 1,
                disk: 0,
                ..Resources::default()
            });
            if !matches!(
                catalog_vtu_ascii_with_bounds_admitted(
                    &args[2],
                    &refusal_budget,
                    &CancellationToken::default()
                ),
                Err(BoundsError::Resource(ResourceError::TooLarge))
            ) || refusal_budget.used().memory != 0
            {
                return Err("expected scanner admission refusal and cleanup".into());
            }
            let budget = Budget::new(Resources {
                memory: cap,
                disk: 0,
                ..Resources::default()
            });
            let before = process_memory_usage()?;
            let process_bytes = before
                .phys_footprint_bytes
                .ok_or("physical footprint unavailable")?;
            let process_lease = budget.try_reserve(Resources {
                memory: process_bytes,
                disk: 0,
                ..Resources::default()
            })?;
            let staging_lease = budget.try_reserve(Resources {
                memory: 1024 * 1024,
                disk: 0,
                ..Resources::default()
            })?;
            let mut staging = vec![0u8; 1024 * 1024];
            staging.fill(1);
            let (catalog, bounds) = catalog_vtu_ascii_with_bounds_admitted(
                &args[2],
                &budget,
                &CancellationToken::default(),
            )?;
            let after = process_memory_usage()?;
            let footprint = after
                .phys_footprint_bytes
                .ok_or("physical footprint unavailable")?;
            if catalog.number_of_points != expected
                || bounds != Some([[-125.75, 250.5], [-42.125, 88.25], [-0.5, 19.875]])
                || footprint > cap
                || budget.peak_used().memory > cap
                || staging[0] != 1
            {
                return Err("scientific stream or memory check failed".into());
            }
            let peak_reserved = budget.peak_used().memory;
            drop(staging);
            drop(staging_lease);
            drop(process_lease);
            if budget.used().memory != 0 {
                return Err("memory leases not released".into());
            }
            println!(
                "{},{expected}|{}|{}|{}|{}|{}|{}|{}",
                start.elapsed().as_micros(),
                host.total_bytes,
                host.available_bytes,
                cap,
                process_bytes,
                footprint,
                after.peak_rss_bytes,
                peak_reserved
            );
        }
        Some("bounds_cancel") => {
            let delay_ms: u64 = args[3].parse()?;
            let path = args[2].clone();
            let token = CancellationToken::default();
            let worker_token = token.clone();
            let worker = thread::spawn(move || {
                catalog_vtu_ascii_with_bounds_cancellable(path, &worker_token)
            });
            thread::sleep(Duration::from_millis(delay_ms));
            let cancel_start = Instant::now();
            token.cancel();
            let result = worker.join().map_err(|_| "worker panic")?;
            let stop_us = cancel_start.elapsed().as_micros();
            if !matches!(result, Err(BoundsError::Cancelled)) {
                return Err(format!("expected Cancelled, got {result:?}").into());
            }
            println!("{stop_us},{delay_ms}");
        }
        Some("composite") => {
            // Measure VTM discovery, selected block bounds, and selected block exact load separately.
            let manifest = Path::new(&args[2]);
            let block_idx: usize = args[3].parse()?;
            let expected_points: usize = args[4].parse()?;
            let t0 = Instant::now();
            let catalog = MultiblockCatalog::open(manifest)?;
            let catalog_us = t0.elapsed().as_micros();
            let entry = catalog
                .lookup_block(&[block_idx])
                .ok_or("composite block missing")?;
            let block_path = manifest
                .parent()
                .unwrap_or(Path::new("."))
                .join(&entry.file);

            let t1 = Instant::now();
            let (vtu_cat, bounds) = catalog_vtu_ascii_with_bounds(&block_path)?;
            let bounds_us = t1.elapsed().as_micros();
            if vtu_cat.number_of_points != expected_points || bounds.is_none() {
                return Err("composite bounds mismatch".into());
            }

            let t2 = Instant::now();
            let selected = catalog.read_block_with_stats(&[block_idx], 1, None)?;
            let exact_load_us = t2.elapsed().as_micros();
            if selected.dataset.points.len() != expected_points || selected.files_opened != 1 {
                return Err("composite exact load mismatch".into());
            }
            println!(
                "{},{},{},{},{}",
                catalog_us + bounds_us,
                catalog_us,
                bounds_us,
                exact_load_us,
                selected.bytes_read
            );
        }
        Some("composite_full") => {
            let manifest = Path::new(&args[2]);
            let block_count: usize = args[3].parse()?;
            let expected_points: usize = args[4].parse()?;
            let catalog = MultiblockCatalog::open(manifest)?;
            if catalog.block_count() != block_count {
                return Err("block count mismatch".into());
            }
            let t = Instant::now();
            for i in 0..block_count {
                let entry = catalog.lookup_block(&[i]).ok_or("block missing")?;
                let path = manifest
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join(&entry.file);
                let (meta, bounds) = catalog_vtu_ascii_with_bounds(path)?;
                if meta.number_of_points != expected_points
                    || bounds != Some([[-125.75, 250.5], [-42.125, 88.25], [-0.5, 19.875]])
                {
                    return Err("full composite bounds mismatch".into());
                }
            }
            let bounds_us = t.elapsed().as_micros();
            let t = Instant::now();
            let mut bytes = 0;
            for i in 0..block_count {
                let read = catalog.read_block_with_stats(&[i], 1, None)?;
                if read.dataset.points.len() != expected_points
                    || read.files_opened != 1
                    || read.dataset.bounds()
                        != Some([[-125.75, 250.5], [-42.125, 88.25], [-0.5, 19.875]])
                {
                    return Err("full composite exact mismatch".into());
                }
                bytes += read.bytes_read;
            }
            println!(
                "{bounds_us},{},{block_count},{bytes}",
                t.elapsed().as_micros()
            );
        }
        Some("composite_assemble") => {
            // Preview (streaming bounds, nothing retained) vs simultaneous assembly of all blocks.
            let manifest = Path::new(&args[2]);
            let block_count: usize = args[3].parse()?;
            let expected_points: u64 = args[4].parse()?;
            let bytes_per_block: u64 = args[5].parse()?;
            let preview_first = args.get(6).map(String::as_str) != Some("assemble_first");
            let expected = [[-125.75, 250.5], [-42.125, 88.25], [-0.5, 19.875]];
            let catalog = MultiblockCatalog::open(manifest)?;
            if catalog.block_count() != block_count {
                return Err("block count mismatch".into());
            }
            let budget = Budget::new(Resources {
                memory: 4 * 1024 * 1024 * 1024,
                disk: 0,
                ..Resources::default()
            });
            let token = CancellationToken::default();
            let run_preview = || -> Result<u128, Box<dyn std::error::Error>> {
                let t = Instant::now();
                let preview = catalog.composite_preview(&budget, &token)?;
                let us = t.elapsed().as_micros();
                if preview.blocks != block_count
                    || preview.points != expected_points * block_count as u64
                    || preview.bounds != Some(expected)
                {
                    return Err("preview mismatch".into());
                }
                Ok(us)
            };
            let (mut preview_us, mut assemble_us) = (0, 0);
            let (mut bytes, mut peak_reserved) = (0, 0);
            for step in 0..2 {
                if (step == 0) == preview_first {
                    preview_us = run_preview()?;
                } else {
                    let t = Instant::now();
                    let assembled =
                        catalog.assemble_composite(1, bytes_per_block, &budget, &token)?;
                    assemble_us = t.elapsed().as_micros();
                    if assembled.datasets.len() != block_count
                        || assembled.points != expected_points * block_count as u64
                        || assembled.bounds != Some(expected)
                    {
                        return Err("assembly mismatch".into());
                    }
                    bytes = assembled.bytes_read;
                    peak_reserved = budget.peak_used().memory;
                }
            }
            if budget.used().memory != 0 {
                return Err("lease not released".into());
            }
            println!("{assemble_us},{preview_us},{block_count},{bytes},{peak_reserved}");
        }
        Some("read_cancel_active") => {
            // Cancel while the decoder is verifiably mid-file; prior published output must survive.
            let manifest = Path::new(&args[2]);
            let percent: u64 = args[3].parse()?;
            let prior_path = Path::new(&args[4]);
            let catalog = MultiblockCatalog::open(manifest)?;
            let entry = catalog.lookup_block(&[0]).ok_or("block missing")?;
            let file_len = std::fs::metadata(manifest.parent().unwrap().join(&entry.file))?.len();
            let sink = PublicationSink::new();
            let prior = read_vtu_ascii(prior_path, 1)?;
            let first = sink.begin_revision(1, 11)?;
            sink.try_publish(1, 11, first.cancellation(), prior.clone())?;
            let fds_before = std::fs::read_dir("/dev/fd")?.count();
            let progress = AtomicU64::new(0);
            let ticket = sink.begin_revision(2, 22)?;
            let threshold = file_len * percent / 100;
            let (result, at_cancel, cancel_at) = thread::scope(|scope| {
                let watcher = scope.spawn(|| {
                    while progress.load(Ordering::Acquire) < threshold {
                        thread::sleep(Duration::from_micros(20));
                    }
                    let seen = progress.load(Ordering::Acquire);
                    let at = Instant::now();
                    ticket.cancel();
                    (seen, at)
                });
                let result =
                    catalog.read_block_observed(&[0], 2, None, ticket.cancellation(), &progress);
                let returned = Instant::now();
                let (seen, at) = watcher.join().unwrap();
                (result, seen, (returned, at))
            });
            let stop_us = cancel_at
                .0
                .saturating_duration_since(cancel_at.1)
                .as_micros();
            let final_bytes = progress.load(Ordering::Acquire);
            if !matches!(result, Err(MultiblockError::Cancelled)) {
                return Err(
                    format!("expected Cancelled, got {:?}", result.map(|r| r.bytes_read)).into(),
                );
            }
            if at_cancel < threshold || final_bytes >= file_len {
                return Err("read was not cancelled mid-file".into());
            }
            let saved = sink.snapshot()?.ok_or("no snapshot")?;
            if saved.revision != 1 || *saved.output != prior {
                return Err("prior output not preserved".into());
            }
            let fds_after = std::fs::read_dir("/dev/fd")?.count();
            if fds_after != fds_before {
                return Err(format!("fd leak {fds_before}->{fds_after}").into());
            }
            println!("{stop_us},{file_len},{at_cancel},{final_bytes},{fds_before},{fds_after}");
        }
        Some("exact_vs_bounds") => {
            // Time metadata+bounds independently from full exact decode on the same VTU.
            let expected: usize = args[3].parse()?;
            let t0 = Instant::now();
            let (cat, bounds) = catalog_vtu_ascii_with_bounds(&args[2])?;
            let bounds_us = t0.elapsed().as_micros();
            let t1 = Instant::now();
            let ds = read_vtu_ascii(&args[2], 1)?;
            let exact_us = t1.elapsed().as_micros();
            if cat.number_of_points != expected
                || ds.points.len() != expected
                || ds.bounds() != bounds
            {
                return Err("exact vs bounds mismatch".into());
            }
            println!("{bounds_us},{exact_us},{}", ds.points.len());
        }
        Some("range") => {
            let offset: u64 = args[3].parse()?;
            let length: u64 = args[4].parse()?;
            let chunk: usize = args[5].parse()?;
            let mut file = File::open(&args[2])?;
            let budget = Budget::new(Resources {
                memory: chunk as u64,
                disk: 0,
                ..Resources::default()
            });
            let mut sum = 0u64;
            let mut observed_peak = 0;
            let bytes = stream_file_range(
                &mut file,
                offset..offset.checked_add(length).ok_or("range overflow")?,
                chunk,
                &budget,
                &CancellationToken::default(),
                |_, data| {
                    observed_peak = observed_peak.max(budget.used().memory);
                    sum += data.iter().map(|&b| b as u64).sum::<u64>();
                    Ok(())
                },
            )?;
            if bytes != length || sum != 24 || budget.used().memory != 0 {
                return Err("range verification failed".into());
            }
            println!(
                "{},{},{},{},{}",
                start.elapsed().as_micros(),
                bytes,
                sum,
                observed_peak,
                budget.used().memory
            );
        }
        Some("physical_stream") => {
            // Stream a selected range (or entire file) of a physically allocated >2x RAM file
            // containing repeating 8-byte pattern [1,2,3,4,5,6,7,8] (byte sum = 36 per 8 bytes).
            let offset: u64 = args[3].parse()?;
            let length: u64 = args[4].parse()?;
            let chunk: usize = args[5].parse()?;
            let expected_sum: u64 = args[6].parse()?;
            let mut file = File::open(&args[2])?;
            let host = host_memory_snapshot()?;
            let budgets = MemoryPolicy::default().compute_budgets(&host, None);
            let budget = Budget::new(Resources {
                memory: budgets
                    .host_budget_bytes
                    .min(64 * 1024 * 1024)
                    .max(chunk as u64),
                disk: 0,
                ..Resources::default()
            });
            let mut sum = 0u64;
            let bytes = stream_file_range(
                &mut file,
                offset..offset.checked_add(length).ok_or("range overflow")?,
                chunk,
                &budget,
                &CancellationToken::default(),
                |_, data| {
                    sum += data.iter().map(|&b| b as u64).sum::<u64>();
                    Ok(())
                },
            )?;
            let proc_mem = process_memory_usage()?;
            if bytes != length || sum != expected_sum || budget.used().memory != 0 {
                return Err(format!(
                    "physical_stream verification failed: bytes={bytes}/{length} sum={sum}/{expected_sum}"
                )
                .into());
            }
            println!(
                "{},{},{},{},{}",
                start.elapsed().as_micros(),
                bytes,
                budget.peak_used().memory,
                proc_mem.peak_rss_bytes,
                budgets.host_budget_bytes,
            );
        }
        Some("b03_resilience") => {
            // Verify non-streamable over-budget refusal, disk-budgeted spill + cleanup,
            // and fault-injected allocation refusal survival + subsequent recovery.
            let dir = Path::new(&args[2]);
            let file_path = Path::new(&args[3]);
            let budget = Budget::new(Resources {
                memory: 1024 * 1024,
                disk: 1024 * 1024,
                ..Resources::default()
            });
            let token = CancellationToken::default();

            // 1. Over-budget refusal.
            let refusal = budget.try_reserve(Resources {
                memory: 2 * 1024 * 1024,
                disk: 0,
                ..Resources::default()
            });
            if refusal.unwrap_err() != ResourceError::TooLarge {
                return Err("expected TooLarge refusal".into());
            }

            // 2. Bounded spill write, readback, and automatic cleanup.
            let spill_path;
            {
                let mut spill = SpillFile::create(dir, 512 * 1024, &budget)?;
                spill_path = spill.path().to_path_buf();
                let payload = vec![42u8; 256 * 1024];
                spill.append(&payload)?;
                let back = spill.read_exact_at(0, 16)?;
                if back != vec![42u8; 16] {
                    return Err("spill readback mismatch".into());
                }
            }
            if spill_path.exists() || budget.used().disk != 0 {
                return Err("spill cleanup failed".into());
            }

            // 3. Fault-injected allocation refusal followed by successful retry.
            let mut file = File::open(file_path)?;
            let fault = stream_file_range_with_fault_limit(
                &mut file,
                0..65536,
                65536,
                &budget,
                &token,
                Some(16384),
                |_, _| Ok(()),
            );
            if !matches!(fault, Err(StreamError::Allocation)) || budget.used().memory != 0 {
                return Err("allocation refusal did not recover cleanly".into());
            }
            let recovered = stream_file_range_with_fault_limit(
                &mut file,
                0..65536,
                16384,
                &budget,
                &token,
                Some(16384),
                |_, _| Ok(()),
            )?;
            if recovered != 65536 || budget.used().memory != 0 {
                return Err("post-refusal recovery failed".into());
            }
            println!(
                "{},{},{}",
                start.elapsed().as_micros(),
                recovered,
                budget.snapshot().refusals
            );
        }
        Some("b09_unresponsive") => {
            // Measure unresponsive isolated CPU worker (ignoring SIGTERM) stopped within grace.
            let grace_ms: u64 = args[2].parse()?;
            let token = CancellationToken::default();
            let cancel = token.clone();
            let trigger = thread::spawn(move || {
                thread::sleep(Duration::from_millis(80));
                cancel.cancel();
            });
            let mut cmd = Command::new("python3");
            cmd.arg("-c").arg(
                "import signal\nsignal.signal(signal.SIGTERM, signal.SIG_IGN)\nwhile True:\n x=0\n for i in range(10000): x+=i\n",
            );
            let policy = ContainmentPolicy {
                mode: ContainmentMode::ProcessGroup,
                grace_period: Duration::from_millis(grace_ms),
                poll_interval: Duration::from_millis(2),
            };
            let outcome = supervise_adapter_with_policy(&mut cmd, &token, policy)?;
            trigger.join().map_err(|_| "trigger panic")?;
            match outcome {
                SupervisedOutcome::Cancelled {
                    escalated_to_kill: true,
                    stop_elapsed,
                } => {
                    println!("{},escalated", stop_elapsed.as_micros());
                }
                other => return Err(format!("unexpected outcome: {other:?}").into()),
            }
        }
        Some("b09_tree_cleanup") => {
            // A worker that ignores SIGTERM, with a child and a grandchild that also ignore it. After
            // cancellation every recorded pid must be gone (kill(pid, 0) fails).
            let grace_ms: u64 = args[2].parse()?;
            let pid_file =
                std::env::temp_dir().join(format!("isogaze-tree-{}.pids", std::process::id()));
            let _ = std::fs::remove_file(&pid_file);
            let token = CancellationToken::default();
            let cancel = token.clone();
            let watch = pid_file.clone();
            let trigger = thread::spawn(move || {
                // Cancel only after the whole tree has recorded its pids, so the tree is really running.
                let t = Instant::now();
                while t.elapsed() < Duration::from_secs(10) {
                    if std::fs::read_to_string(&watch).is_ok_and(|s| s.lines().count() >= 3) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(2));
                }
                thread::sleep(Duration::from_millis(30));
                cancel.cancel();
            });
            let script = format!(
                "trap '' TERM; (trap '' TERM; (trap '' TERM; echo $$ >> {pf}; while :; do :; done) & echo $$ >> {pf}; while :; do :; done) & echo $$ >> {pf}; wait",
                pf = pid_file.display()
            );
            let mut cmd = Command::new("sh");
            cmd.arg("-c").arg(script);
            let policy = ContainmentPolicy {
                mode: ContainmentMode::ProcessGroup,
                grace_period: Duration::from_millis(grace_ms),
                poll_interval: Duration::from_millis(2),
            };
            let outcome = supervise_adapter_with_policy(&mut cmd, &token, policy)?;
            trigger.join().map_err(|_| "trigger panic")?;
            let SupervisedOutcome::Cancelled {
                stop_elapsed,
                escalated_to_kill,
            } = outcome
            else {
                return Err(format!("unexpected outcome: {outcome:?}").into());
            };
            let pids: Vec<i32> = std::fs::read_to_string(&pid_file)?
                .lines()
                .filter_map(|l| l.trim().parse().ok())
                .collect();
            let _ = std::fs::remove_file(&pid_file);
            if pids.len() < 3 {
                return Err("process tree did not start".into());
            }
            // Give the kernel a moment to reap orphans, then require every pid to be gone.
            thread::sleep(Duration::from_millis(100));
            let alive: Vec<i32> = pids
                .iter()
                .copied()
                .filter(|pid| {
                    Command::new("kill")
                        .args(["-0", &pid.to_string()])
                        .stderr(std::process::Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success())
                })
                .collect();
            if !alive.is_empty() {
                return Err(format!("surviving pids {alive:?}").into());
            }
            println!(
                "{},{},{},{}",
                stop_elapsed.as_micros(),
                escalated_to_kill,
                pids.len(),
                alive.len()
            );
        }
        Some("cancel") => {
            let offset: u64 = args[3].parse()?;
            let length: u64 = args[4].parse()?;
            let chunk: usize = args[5].parse()?;
            let mut file = File::open(&args[2])?;
            let budget = Budget::new(Resources {
                memory: chunk as u64,
                disk: 0,
                ..Resources::default()
            });
            let token = CancellationToken::default();
            let mut chunks = 0;
            let mut cancelled_at = None;
            let result = stream_file_range(
                &mut file,
                offset..offset.checked_add(length).ok_or("range overflow")?,
                chunk,
                &budget,
                &token,
                |_, _| {
                    chunks += 1;
                    if chunks == 10 {
                        cancelled_at = Some(Instant::now());
                        token.cancel();
                    }
                    Ok(())
                },
            );
            let elapsed = cancelled_at
                .ok_or("stream ended before cancellation")?
                .elapsed()
                .as_micros();
            if !matches!(result, Err(StreamError::Resource(ResourceError::Cancelled)))
                || chunks != 10
                || budget.used().memory != 0
            {
                return Err("cancellation verification failed".into());
            }
            println!("{elapsed},{chunks},{}", budget.used().memory);
        }
        _ => return Err("unknown probe command".into()),
    }
    Ok(())
}
