use isogaze_core::resources::available_disk_bytes;
#[cfg(unix)]
use isogaze_core::resources::{
    ContainmentMode, ContainmentPolicy, SupervisedOutcome, platform_containment_capabilities,
    supervise_adapter, supervise_adapter_with_policy,
};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use isogaze_core::resources::{
    HostMemorySnapshot, MemoryPolicy, host_memory_snapshot, process_memory_usage,
};
use isogaze_core::{
    execution::{ExecutionError, estimate_graph_peak_bytes, execute_graph_admitted},
    graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
    resources::{
        Budget, BudgetedCache, ByteCache, CacheKey, ResourceError, Resources,
        SharedCancellationGroup, SpillError, SpillFile, StreamError, project_chunks,
        send_with_backpressure, stream_file_range, stream_file_range_with_fault_limit,
    },
    vtk_xml::parse_vtu_ascii,
};
use std::{
    io::{Seek, SeekFrom, Write},
    sync::Arc,
    thread,
    time::Duration,
};
#[cfg(unix)]
use std::{process::Command, time::Instant};

#[test]
fn admission_refuses_before_allocation_and_releases_on_drop() {
    let budget = Budget::new(Resources {
        memory: 100,
        disk: 50,
        ..Resources::default()
    });
    let lease = budget
        .try_reserve(Resources {
            memory: 80,
            disk: 40,
            ..Resources::default()
        })
        .unwrap();
    assert_eq!(
        budget
            .try_reserve(Resources {
                memory: 21,
                disk: 0,
                ..Resources::default()
            })
            .unwrap_err(),
        ResourceError::Busy
    );
    assert_eq!(
        budget
            .try_reserve(Resources {
                memory: 101,
                disk: 0,
                ..Resources::default()
            })
            .unwrap_err(),
        ResourceError::TooLarge
    );
    let snap = budget.snapshot();
    assert_eq!(
        snap.used,
        Resources {
            memory: 80,
            disk: 40,
            ..Resources::default()
        }
    );
    assert_eq!(
        snap.peak_used,
        Resources {
            memory: 80,
            disk: 40,
            ..Resources::default()
        }
    );
    assert_eq!(snap.active_leases, 1);
    assert_eq!(snap.refusals, 2);
    drop(lease);
    assert_eq!(budget.used(), Resources::default());
    assert_eq!(budget.snapshot().active_leases, 0);
}

#[test]
fn projected_chunks_and_cache_are_bounded_and_isolated_by_key() {
    assert_eq!(
        project_chunks(9..21, 100, 10, 64)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![0..64, 64..128, 128..192]
    );
    assert!(matches!(
        project_chunks(0..1, 100, 0, 64),
        Err(ResourceError::InvalidExtent)
    ));
    assert!(matches!(
        project_chunks(u64::MAX - 1..u64::MAX, u64::MAX, 1, 2),
        Err(ResourceError::InvalidExtent)
    ));
    let mut cache = ByteCache::new(4);
    cache.insert(("source-a", 1), vec![1, 2]).unwrap();
    cache.insert(("source-b", 1), vec![3, 4]).unwrap();
    assert_eq!(cache.get(&("source-a", 2)), None);
    assert_eq!(cache.get(&("source-a", 1)), Some(&[1, 2][..]));
    cache.insert(("source-c", 1), vec![5, 6]).unwrap();
    assert_eq!(cache.get(&("source-b", 1)), None);
    assert_eq!(cache.bytes(), 4);
}

#[test]
fn budgeted_cache_reserves_memory_and_separates_canonical_keys() {
    let budget = Budget::new(Resources {
        memory: 8,
        disk: 0,
        ..Resources::default()
    });
    let mut cache = BudgetedCache::<CacheKey>::new(6, &budget).unwrap();
    assert_eq!(budget.used().memory, 6);
    let k1 = CacheKey {
        source_id: "case-1".into(),
        generation: 1,
        schema_version: 1,
        reader_version: "vtu-1".into(),
        partition: "p0".into(),
        method: "exact".into(),
        precision: "f64".into(),
    };
    let mut k2 = k1.clone();
    k2.precision = "f32".into();
    cache.insert(k1.clone(), vec![1, 2, 3]).unwrap();
    cache.insert(k2.clone(), vec![4, 5, 6]).unwrap();
    assert_eq!(cache.get(&k1), Some(&[1, 2, 3][..]));
    assert_eq!(cache.get(&k2), Some(&[4, 5, 6][..]));
    let mut k3 = k1.clone();
    k3.generation = 2;
    cache.insert(k3.clone(), vec![7, 8, 9]).unwrap();
    assert_eq!(cache.get(&k1), None);
    assert_eq!(cache.bytes(), 6);
    drop(cache);
    assert_eq!(budget.used().memory, 0);
}

#[test]
fn available_disk_bytes_reports_free_space_on_every_supported_platform() {
    assert!(available_disk_bytes(std::env::temp_dir()).unwrap() > 0);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn host_process_disk_inspection_and_memory_policy_account_for_unified_vs_discrete() {
    let host = host_memory_snapshot().unwrap();
    assert!(host.total_bytes >= 256 * 1024 * 1024);
    assert!(host.available_bytes <= host.total_bytes);

    let proc_mem = process_memory_usage().unwrap();
    assert!(proc_mem.peak_rss_bytes > 0);
    #[cfg(target_os = "macos")]
    {
        assert!(proc_mem.current_rss_bytes.is_some());
        assert!(proc_mem.phys_footprint_bytes.is_some());
    }

    let free_disk = available_disk_bytes(std::env::temp_dir()).unwrap();
    assert!(free_disk > 0);

    let policy = MemoryPolicy::default();
    let unified = policy.compute_budgets(
        &HostMemorySnapshot {
            total_bytes: 16 * 1024 * 1024 * 1024,
            available_bytes: 10 * 1024 * 1024 * 1024,
            unified_memory: true,
        },
        None,
    );
    assert!(unified.shared_memory_pool);
    assert!(unified.host_budget_bytes <= (10 * 1024 * 1024 * 1024 * 60) / 100);
    assert_eq!(
        unified.combined_unified_cap_bytes,
        Some(unified.gpu_budget_bytes)
    );
    assert!(unified.gpu_budget_bytes <= unified.host_budget_bytes);

    let discrete = policy.compute_budgets(
        &HostMemorySnapshot {
            total_bytes: 32 * 1024 * 1024 * 1024,
            available_bytes: 20 * 1024 * 1024 * 1024,
            unified_memory: false,
        },
        Some(8 * 1024 * 1024 * 1024),
    );
    assert!(!discrete.shared_memory_pool);
    assert_eq!(discrete.combined_unified_cap_bytes, None);
    assert!(discrete.gpu_budget_bytes <= (8 * 1024 * 1024 * 1024 * 70) / 100);
}

#[test]
fn spill_file_enforces_disk_budget_and_cleans_up_on_drop() {
    let dir = std::env::temp_dir().join(format!(
        "isogaze-spill-test-{}-{:?}",
        std::process::id(),
        thread::current().id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let budget = Budget::new(Resources {
        memory: 0,
        disk: 1024,
        ..Resources::default()
    });
    let spill_path;
    {
        let mut spill = SpillFile::create(&dir, 512, &budget).unwrap();
        spill_path = spill.path().to_path_buf();
        assert_eq!(budget.used().disk, 512);
        let off = spill.append(b"hello-spill").unwrap();
        assert_eq!(off, 0);
        assert_eq!(spill.read_exact_at(0, 11).unwrap(), b"hello-spill");
        assert!(matches!(
            spill.append(&vec![0u8; 600]),
            Err(SpillError::LimitExceeded { limit: 512 })
        ));
        assert!(matches!(
            SpillFile::create(&dir, 600, &budget),
            Err(SpillError::Resource(ResourceError::Busy))
        ));
    }
    assert!(!spill_path.exists());
    assert_eq!(budget.used().disk, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fault_injected_allocation_refusal_preserves_budget_and_recovery() {
    let path = std::env::temp_dir().join(format!(
        "isogaze-alloc-fault-{}-{:?}",
        std::process::id(),
        thread::current().id()
    ));
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    file.write_all(b"0123456789abcdef").unwrap();
    let budget = Budget::new(Resources {
        memory: 1024,
        disk: 0,
        ..Resources::default()
    });
    let token = CancellationToken::default();

    assert!(matches!(
        stream_file_range_with_fault_limit(
            &mut file,
            0..16,
            16,
            &budget,
            &token,
            Some(4),
            |_, _| Ok(())
        ),
        Err(StreamError::Allocation)
    ));

    assert_eq!(budget.used(), Resources::default());
    let mut recovered = Vec::new();
    let bytes = stream_file_range_with_fault_limit(
        &mut file,
        0..16,
        4,
        &budget,
        &token,
        Some(4),
        |_, chunk| {
            recovered.extend_from_slice(chunk);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(bytes, 16);
    assert_eq!(recovered, b"0123456789abcdef");
    assert_eq!(budget.used(), Resources::default());
    drop(file);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn graph_execution_participates_in_budget_admission() {
    let fixture = include_str!("../../../fixtures/phase-02/f-cube.vtu");
    let dataset = Arc::new(parse_vtu_ascii(fixture, 1).unwrap());
    let graph = GraphRevision::build(
        1,
        vec![
            Node {
                id: NodeId(1),
                operation: Operation::Source { generation: 1 },
                inputs: vec![],
            },
            Node {
                id: NodeId(2),
                operation: Operation::Surface,
                inputs: vec![NodeId(1)],
            },
        ],
    )
    .unwrap();
    let peak = estimate_graph_peak_bytes(&graph, &dataset);
    assert!(peak >= 4096);
    let tiny = Budget::new(Resources {
        memory: peak - 1,
        disk: 0,
        ..Resources::default()
    });
    assert_eq!(
        execute_graph_admitted(
            &graph,
            Arc::clone(&dataset),
            1,
            &CancellationToken::default(),
            &tiny,
            peak,
        )
        .unwrap_err(),
        ExecutionError::Resource(ResourceError::TooLarge)
    );
    assert_eq!(tiny.used(), Resources::default());

    let ok_budget = Budget::new(Resources {
        memory: peak * 2,
        disk: 0,
        ..Resources::default()
    });
    let admitted = execute_graph_admitted(
        &graph,
        dataset,
        1,
        &CancellationToken::default(),
        &ok_budget,
        peak,
    )
    .unwrap();
    assert_eq!(admitted.outputs.len(), 2);
    assert_eq!(ok_budget.used().memory, peak);
    drop(admitted);
    assert_eq!(ok_budget.used().memory, 0);
}

#[test]
fn shared_dependency_continues_until_all_consumers_cancel() {
    let group = SharedCancellationGroup::new();
    let mut consumer_a = group.register_consumer();
    let mut consumer_b = group.register_consumer();
    assert_eq!(group.active_consumers(), 2);
    assert!(!group.upstream_token().is_cancelled());

    consumer_a.cancel();
    assert!(consumer_a.is_cancelled());
    assert!(!consumer_b.is_cancelled());
    assert!(!group.upstream_token().is_cancelled());
    assert_eq!(group.active_consumers(), 1);

    consumer_b.cancel();
    assert!(consumer_b.is_cancelled());
    assert!(group.upstream_token().is_cancelled());
    assert_eq!(group.active_consumers(), 0);
}

#[cfg(unix)]
#[test]
fn cancelled_adapter_is_killed_and_reaped() {
    let token = CancellationToken::default();
    let cancel = token.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        cancel.cancel();
    });
    let start = Instant::now();
    let result = supervise_adapter(Command::new("sleep").arg("30"), &token).unwrap();
    t.join().unwrap();
    assert!(result.is_none());
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[cfg(unix)]
#[test]
fn unresponsive_cpu_worker_ignoring_sigterm_is_force_killed_within_grace_period() {
    let caps = platform_containment_capabilities();
    assert!(caps.process_group_termination);
    assert!(caps.graceful_term_then_kill);

    let ready = std::env::temp_dir().join(format!("isogaze-sigterm-ready-{}", std::process::id()));
    let _ = std::fs::remove_file(&ready);
    let token = CancellationToken::default();
    let cancel = token.clone();
    let ready_marker = ready.clone();
    let trigger = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready_marker.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        cancel.cancel();
    });
    let mut cmd = Command::new("python3");
    cmd.arg("-c")
        .arg("import signal,sys\nsignal.signal(signal.SIGTERM, signal.SIG_IGN)\nopen(sys.argv[1], 'w').close()\nwhile True:\n x=0\n for i in range(10000): x+=i\n")
        .arg(&ready);
    let policy = ContainmentPolicy {
        mode: ContainmentMode::ProcessGroup,
        grace_period: Duration::from_millis(250),
        poll_interval: Duration::from_millis(2),
    };
    let outcome = supervise_adapter_with_policy(&mut cmd, &token, policy).unwrap();
    trigger.join().unwrap();
    let _ = std::fs::remove_file(&ready);
    match outcome {
        SupervisedOutcome::Cancelled {
            escalated_to_kill,
            stop_elapsed,
        } => {
            assert!(escalated_to_kill, "expected SIGKILL escalation");
            assert!(
                stop_elapsed >= Duration::from_millis(200) && stop_elapsed < Duration::from_secs(5),
                "unexpected stop_elapsed: {stop_elapsed:?}"
            );
        }
        other => panic!("expected Cancelled, got {other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn cooperative_worker_exits_gracefully_on_sigterm_without_escalation() {
    let token = CancellationToken::default();
    let cancel = token.clone();
    let trigger = thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        cancel.cancel();
    });
    let mut cmd = Command::new("python3");
    cmd.arg("-c")
        .arg("import signal,sys,time\nsignal.signal(signal.SIGTERM, lambda *_: sys.exit(0))\ntime.sleep(30)\n");
    let policy = ContainmentPolicy {
        mode: ContainmentMode::ProcessGroup,
        grace_period: Duration::from_secs(2),
        poll_interval: Duration::from_millis(2),
    };
    let outcome = supervise_adapter_with_policy(&mut cmd, &token, policy).unwrap();
    trigger.join().unwrap();
    match outcome {
        SupervisedOutcome::Cancelled {
            escalated_to_kill,
            stop_elapsed,
        } => {
            assert!(
                !escalated_to_kill,
                "cooperative worker should exit on SIGTERM"
            );
            assert!(stop_elapsed < Duration::from_secs(2));
        }
        other => panic!("expected Cancelled, got {other:?}"),
    }
}

#[test]
fn blocked_producer_stops_on_cancellation() {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    sender.send(1).unwrap();
    let token = CancellationToken::default();
    let cancel = token.clone();
    let worker = thread::spawn(move || send_with_backpressure(&sender, 2, &token));
    thread::sleep(Duration::from_millis(30));
    cancel.cancel();
    assert_eq!(worker.join().unwrap(), Err(2));
    assert_eq!(receiver.recv().unwrap(), 1);
}

#[cfg(unix)]
#[test]
fn cancellation_stops_adapter_descendants() {
    let marker = std::env::temp_dir().join(format!(
        "isogaze-child-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let ready = marker.with_extension("ready");
    let token = CancellationToken::default();
    let worker_token = token.clone();
    let output_marker = marker.clone();
    let output_ready = ready.clone();
    let worker = thread::spawn(move || {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg("(touch \"$2\"; sleep 1; touch \"$1\") & wait")
            .arg("adapter")
            .arg(output_marker)
            .arg(output_ready);
        supervise_adapter(&mut command, &worker_token)
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    let started = ready.exists();
    token.cancel();
    assert!(worker.join().unwrap().unwrap().is_none());
    assert!(started, "descendant did not start");
    std::fs::remove_file(ready).unwrap();
    thread::sleep(Duration::from_millis(1200));
    assert!(!marker.exists(), "descendant survived cancellation");
}

#[test]
fn streaming_reserves_buffer_and_reads_only_selected_range() {
    let path = std::env::temp_dir().join(format!(
        "isogaze-stream-{}-{:?}",
        std::process::id(),
        thread::current().id()
    ));
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    file.set_len(1_000_000_000).unwrap();
    file.seek(SeekFrom::Start(999_999_992)).unwrap();
    file.write_all(b"selected").unwrap();
    let budget = Budget::new(Resources {
        memory: 4,
        disk: 0,
        ..Resources::default()
    });
    let token = CancellationToken::default();
    let mut result = Vec::new();
    let bytes = stream_file_range(
        &mut file,
        999_999_992..1_000_000_000,
        4,
        &budget,
        &token,
        |_, chunk| {
            assert_eq!(budget.used().memory, 4);
            result.extend_from_slice(chunk);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(bytes, 8);
    assert_eq!(result, b"selected");
    assert_eq!(budget.used(), Resources::default());
    assert!(matches!(
        stream_file_range(&mut file, 0..10, 5, &budget, &token, |_, _| Ok(())),
        Err(StreamError::Resource(ResourceError::TooLarge))
    ));
    token.cancel();
    assert!(matches!(
        stream_file_range(&mut file, 0..10, 4, &budget, &token, |_, _| Ok(())),
        Err(StreamError::Resource(ResourceError::Cancelled))
    ));
    assert_eq!(budget.used(), Resources::default());
    drop(file);
    std::fs::remove_file(path).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn restricted_adapter_cannot_fork_detached_descendants() {
    use isogaze_core::resources::supervise_adapter_no_fork;
    use std::ffi::OsStr;
    let code =
        "import os,sys\ntry:\n os.fork()\nexcept PermissionError:\n sys.exit(0)\nsys.exit(42)";
    let interpreter = std::process::Command::new("/usr/bin/python3")
        .args(["-c", "import sys;print(sys.executable,end='')"])
        .output()
        .unwrap()
        .stdout;
    let interpreter = String::from_utf8(interpreter).unwrap();
    let status = supervise_adapter_no_fork(
        OsStr::new(&interpreter),
        &[OsStr::new("-c"), OsStr::new(code)],
        &CancellationToken::default(),
    )
    .unwrap()
    .unwrap();
    assert!(
        status.success(),
        "adapter could fork or failed to start: {status}"
    );
}
