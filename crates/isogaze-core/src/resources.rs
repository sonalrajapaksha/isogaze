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
    /// Renderer or GPU-shared memory. On unified-memory hosts this is a separate ledger, not a
    /// measured VRAM figure.
    pub shared: u64,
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
        if amount.memory > account.limit.memory
            || amount.disk > account.limit.disk
            || amount.shared > account.limit.shared
        {
            return Err(ResourceError::TooLarge);
        }
        if amount.memory > account.limit.memory - account.used.memory
            || amount.disk > account.limit.disk - account.used.disk
            || amount.shared > account.limit.shared - account.used.shared
        {
            return Err(ResourceError::Busy);
        }
        account.used.memory += amount.memory;
        account.used.disk += amount.disk;
        account.used.shared += amount.shared;
        Ok(Lease {
            account: Arc::clone(&self.0),
            amount,
        })
    }
    pub fn used(&self) -> Resources {
        self.0.lock().unwrap().used
    }
    pub fn limit(&self) -> Resources {
        self.0.lock().unwrap().limit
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
        a.used.shared -= self.amount.shared;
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

/// Outcome of a supervised adapter run.
#[derive(Debug, Clone, Copy)]
pub struct SupervisedExit {
    /// `None` when cancelled or killed for exceeding the memory limit.
    pub status: Option<ExitStatus>,
    /// Largest footprint observed by polling the process group, when the platform can sample it.
    /// A worker that exits within one poll interval can finish with no sample (`None`).
    pub peak_footprint: Option<u64>,
    /// The group was killed because a sample exceeded the requested limit.
    pub over_limit: bool,
}

/// Run an adapter in a separate process group. Cancellation kills the group and reaps its leader.
/// Descendants that deliberately leave the group require a stronger OS containment mechanism.
#[cfg(unix)]
pub fn supervise_adapter(
    command: &mut Command,
    cancellation: &CancellationToken,
) -> std::io::Result<Option<ExitStatus>> {
    Ok(supervise_adapter_measured(command, cancellation, None)?.status)
}

/// As `supervise_adapter`, additionally sampling the group's memory footprint every poll and
/// killing the group when a sample exceeds `memory_limit`. A limit on a platform without a
/// sampler is refused with `ErrorKind::Unsupported` before anything is spawned. The limit is
/// polled, so an allocation burst shorter than one poll interval can exceed it before the kill.
#[cfg(unix)]
pub fn supervise_adapter_measured(
    command: &mut Command,
    cancellation: &CancellationToken,
    memory_limit: Option<u64>,
) -> std::io::Result<SupervisedExit> {
    use crate::footprint;
    use std::os::unix::process::CommandExt;
    if memory_limit.is_some() && !footprint::sampling_available() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "worker memory limits cannot be enforced on this platform",
        ));
    }
    let cancelled = SupervisedExit {
        status: None,
        peak_footprint: None,
        over_limit: false,
    };
    if cancellation.is_cancelled() {
        return Ok(cancelled);
    }
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let group =
        i32::try_from(child.id()).map_err(|_| std::io::Error::other("child PID out of range"))?;
    let terminate = || {
        // The child starts a dedicated process group, so the negative PID targets that group.
        let result = unsafe { libc::kill(-group, libc::SIGKILL) };
        if result == 0 {
            Ok(())
        } else {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ESRCH) {
                Ok(())
            } else {
                Err(error)
            }
        }
    };
    let mut peak: Option<u64> = None;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                terminate()?;
                return Ok(SupervisedExit {
                    status: Some(status),
                    peak_footprint: peak,
                    over_limit: false,
                });
            }
            Ok(None) => {}
            Err(error) => {
                let _ = terminate();
                let _ = child.wait();
                return Err(error);
            }
        }
        if let Some(sample) = footprint::sample_group(group) {
            let observed = sample.observed();
            peak = Some(peak.map_or(observed, |p| p.max(observed)));
            if memory_limit.is_some_and(|limit| observed > limit) {
                let killed = terminate();
                let waited = child.wait();
                killed?;
                waited?;
                return Ok(SupervisedExit {
                    status: None,
                    peak_footprint: peak,
                    over_limit: true,
                });
            }
        }
        if cancellation.is_cancelled() {
            let killed = terminate();
            let waited = child.wait();
            killed?;
            waited?;
            return Ok(SupervisedExit {
                status: None,
                peak_footprint: peak,
                over_limit: false,
            });
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(not(unix))]
pub fn supervise_adapter(
    _command: &mut Command,
    _cancellation: &CancellationToken,
) -> std::io::Result<Option<ExitStatus>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "adapter process-tree isolation is unavailable on this platform",
    ))
}

#[cfg(not(unix))]
pub fn supervise_adapter_measured(
    _command: &mut Command,
    _cancellation: &CancellationToken,
    _memory_limit: Option<u64>,
) -> std::io::Result<SupervisedExit> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "adapter process-tree isolation is unavailable on this platform",
    ))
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

/// Stream a byte range with one budgeted buffer. The callback must not retain copies
/// without separately accounting for them. This does not limit unrelated process memory.
pub fn stream_file_range<F>(
    file: &mut std::fs::File,
    range: Range<u64>,
    chunk_bytes: usize,
    budget: &Budget,
    cancellation: &CancellationToken,
    mut consume: F,
) -> Result<u64, StreamError>
where
    F: FnMut(u64, &[u8]) -> std::io::Result<()>,
{
    use std::io::{Read, Seek, SeekFrom};
    if range.start > range.end || range.end > file.metadata()?.len() || chunk_bytes == 0 {
        return Err(ResourceError::InvalidExtent.into());
    }
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    let length = range.end - range.start;
    if length == 0 {
        return Ok(0);
    }
    let buffer_bytes = usize::try_from(length.min(chunk_bytes as u64))
        .map_err(|_| ResourceError::InvalidExtent)?;
    let _lease = budget.try_reserve(Resources {
        memory: buffer_bytes as u64,
        disk: 0,
        ..Resources::default()
    })?;
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(buffer_bytes)
        .map_err(|_| StreamError::Allocation)?;
    if buffer.capacity() > buffer_bytes {
        return Err(StreamError::Allocation);
    }
    buffer.resize(buffer_bytes, 0);
    file.seek(SeekFrom::Start(range.start))?;
    let mut offset = range.start;
    while offset < range.end {
        if cancellation.is_cancelled() {
            return Err(ResourceError::Cancelled.into());
        }
        let count = usize::try_from((range.end - offset).min(buffer_bytes as u64))
            .map_err(|_| ResourceError::InvalidExtent)?;
        file.read_exact(&mut buffer[..count])?;
        if cancellation.is_cancelled() {
            return Err(ResourceError::Cancelled.into());
        }
        consume(offset, &buffer[..count])?;
        offset += count as u64;
    }
    Ok(length)
}

#[derive(Debug, Error)]
pub enum StreamError {
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("unable to allocate the requested bounded buffer")]
    Allocation,
}

/// Run a single-process adapter with macOS process creation denied by sandbox-exec.
/// The profile does not restrict filesystem, network, or other operations.
#[cfg(target_os = "macos")]
pub fn supervise_adapter_no_fork(
    program: &std::ffi::OsStr,
    args: &[&std::ffi::OsStr],
    cancellation: &CancellationToken,
) -> std::io::Result<Option<ExitStatus>> {
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command
        .arg("-p")
        .arg("(version 1)(allow default)(deny process-fork)")
        .arg(program)
        .args(args);
    supervise_adapter(&mut command, cancellation)
}
