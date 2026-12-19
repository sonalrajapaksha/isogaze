//! Resource primitives for readers. Callers must hold leases for the lifetime of allocations.
use crate::graph::CancellationToken;
use std::{
    collections::{BTreeMap, VecDeque},
    ops::Range,
    process::{Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use thiserror::Error;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resources {
    pub memory: u64,
    pub disk: u64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ResourceError {
    #[error("request exceeds resource budget")]
    TooLarge,
    #[error("resources temporarily unavailable; retry when existing leases are released")]
    Busy,
    #[error("invalid or overflowing chunk extent")]
    InvalidExtent,
    #[error("request cancelled")]
    Cancelled,
}

#[derive(Debug)]
struct Account {
    limit: Resources,
    used: Resources,
}
#[derive(Debug, Clone)]
pub struct Budget(Arc<Mutex<Account>>);
impl Budget {
    pub fn new(limit: Resources) -> Self {
        Self(Arc::new(Mutex::new(Account {
            limit,
            used: Resources::default(),
        })))
    }
    /// Reserve peak memory and temporary disk before starting work. Refusal allocates nothing.
    pub fn try_reserve(&self, amount: Resources) -> Result<Lease, ResourceError> {
        let mut account = self.0.lock().unwrap();
        if amount.memory > account.limit.memory || amount.disk > account.limit.disk {
            return Err(ResourceError::TooLarge);
        }
        if amount.memory > account.limit.memory - account.used.memory
            || amount.disk > account.limit.disk - account.used.disk
        {
            return Err(ResourceError::Busy);
        }
        account.used.memory += amount.memory;
        account.used.disk += amount.disk;
        Ok(Lease {
            account: Arc::clone(&self.0),
            amount,
        })
    }
    pub fn used(&self) -> Resources {
        self.0.lock().unwrap().used
    }
}
#[derive(Debug)]
pub struct Lease {
    account: Arc<Mutex<Account>>,
    amount: Resources,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut a = self.account.lock().unwrap();
        a.used.memory -= self.amount.memory;
        a.used.disk -= self.amount.disk;
    }
}

/// Return physical chunk byte ranges intersecting a logical item range.
pub fn project_chunks(
    selection: Range<u64>,
    total_items: u64,
    items_per_chunk: u64,
    bytes_per_chunk: u64,
) -> Result<impl Iterator<Item = Range<u64>>, ResourceError> {
    if items_per_chunk == 0
        || bytes_per_chunk == 0
        || selection.start > selection.end
        || selection.end > total_items
    {
        return Err(ResourceError::InvalidExtent);
    }
    let (start, end) = if selection.is_empty() {
        (0, 0)
    } else {
        let first = selection.start / items_per_chunk;
        let last = (selection.end - 1) / items_per_chunk;
        let start = first
            .checked_mul(bytes_per_chunk)
            .ok_or(ResourceError::InvalidExtent)?;
        let end = last
            .checked_add(1)
            .and_then(|n| n.checked_mul(bytes_per_chunk))
            .ok_or(ResourceError::InvalidExtent)?;
        (start, end)
    };
    Ok((start..end)
        .step_by(usize::try_from(bytes_per_chunk).map_err(|_| ResourceError::InvalidExtent)?)
        .map(move |offset| offset..offset + bytes_per_chunk))
}

/// Byte cache with deterministic least-recently-used eviction and no escaped allocations.
#[derive(Debug)]
pub struct ByteCache<K: Ord + Clone> {
    limit: usize,
    bytes: usize,
    entries: BTreeMap<K, Vec<u8>>,
    order: VecDeque<K>,
}
impl<K: Ord + Clone> ByteCache<K> {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            bytes: 0,
            entries: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    pub fn get(&mut self, key: &K) -> Option<&[u8]> {
        if self.entries.contains_key(key) {
            self.order.retain(|k| k != key);
            self.order.push_back(key.clone());
        }
        self.entries.get(key).map(Vec::as_slice)
    }
    pub fn insert(&mut self, key: K, value: Vec<u8>) -> Result<(), Vec<u8>> {
        if value.len() > self.limit {
            return Err(value);
        }
        if let Some(old) = self.entries.remove(&key) {
            self.bytes -= old.len();
            self.order.retain(|k| k != &key);
        }
        while value.len() > self.limit - self.bytes {
            let old = self.order.pop_front().expect("cache accounting");
            self.bytes -= self.entries.remove(&old).expect("cache order").len();
        }
        self.bytes += value.len();
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
        Ok(())
    }
}

/// Run an adapter in a separate process. Cancellation kills and reaps the child.
/// Output is deliberately not piped, avoiding an unbounded in-memory capture.
pub fn supervise_adapter(
    command: &mut Command,
    cancellation: &CancellationToken,
) -> std::io::Result<Option<ExitStatus>> {
    if cancellation.is_cancelled() {
        return Ok(None);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
        if cancellation.is_cancelled() {
            // An already-exited child can race with kill; wait always reaps it.
            let kill = child.kill();
            let status = child.wait();
            match (kill, status) {
                (_, Ok(_)) => return Ok(None),
                (Err(e), Err(_)) => return Err(e),
                (_, Err(e)) => return Err(e),
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Send through a bounded channel, waiting for capacity while remaining cancellable.
pub fn send_with_backpressure<T>(
    sender: &std::sync::mpsc::SyncSender<T>,
    mut item: T,
    cancellation: &CancellationToken,
) -> Result<(), T> {
    loop {
        if cancellation.is_cancelled() {
            return Err(item);
        }
        match sender.try_send(item) {
            Ok(()) => return Ok(()),
            Err(std::sync::mpsc::TrySendError::Disconnected(value)) => return Err(value),
            Err(std::sync::mpsc::TrySendError::Full(value)) => {
                item = value;
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
