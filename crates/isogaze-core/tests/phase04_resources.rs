use isogaze_core::{
    graph::CancellationToken,
    resources::{Budget, ByteCache, ResourceError, Resources, project_chunks, supervise_adapter},
};
use std::{
    process::Command,
    thread,
    time::{Duration, Instant},
};

#[test]
fn admission_refuses_before_allocation_and_releases_on_drop() {
    let budget = Budget::new(Resources {
        memory: 100,
        disk: 50,
    });
    let lease = budget
        .try_reserve(Resources {
            memory: 80,
            disk: 40,
        })
        .unwrap();
    assert_eq!(
        budget
            .try_reserve(Resources {
                memory: 21,
                disk: 0
            })
            .unwrap_err(),
        ResourceError::Busy
    );
    assert_eq!(
        budget
            .try_reserve(Resources {
                memory: 101,
                disk: 0
            })
            .unwrap_err(),
        ResourceError::TooLarge
    );
    assert_eq!(
        budget.used(),
        Resources {
            memory: 80,
            disk: 40
        }
    );
    drop(lease);
    assert_eq!(budget.used(), Resources::default());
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

#[test]
fn blocked_producer_stops_on_cancellation() {
    use isogaze_core::resources::send_with_backpressure;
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
