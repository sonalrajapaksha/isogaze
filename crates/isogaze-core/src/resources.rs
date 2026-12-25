use crate::{confinement::FilesystemConfinement, graph::CancellationToken};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    ops::Range,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[cfg(unix)]
use std::{process::Stdio, time::Instant};
use thiserror::Error;

static NEXT_SPILL_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resources {
    pub memory: u64,
    pub disk: u64,
    pub shared: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BudgetSnapshot {
    pub limit: Resources,
    pub used: Resources,
    pub peak_used: Resources,
    pub active_leases: usize,
    pub refusals: u64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ResourceError {
    #[error(
        "not enough memory: this needs more than Isogaze may use on this computer. Close other programs and try again, or use a smaller model"
    )]
    TooLarge,
    #[error(
        "not enough free memory at the moment. Close other programs, or wait until the running work is finished, and try again"
    )]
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
    peak_used: Resources,
    active_leases: usize,
    refusals: u64,
    unallocated: BTreeMap<u64, Resources>,
    next_lease: u64,
}

#[derive(Debug, Default)]
pub(crate) struct MemoryHeadroom {
    pub memory: Option<u64>,
    pub shared: Option<u64>,
    pub most_shared: Option<u64>,
    pub is_one_pool: bool,
    pub host_free: Option<u64>,
}

pub(crate) struct ReservationFailure {
    pub error: ResourceError,
    pub limit: Resources,
    pub used: Resources,
    pub headroom: MemoryHeadroom,
}

#[derive(Clone)]
pub struct Budget {
    account: Arc<Mutex<Account>>,
    refresh: Option<Arc<dyn Fn(Resources) -> MemoryHeadroom + Send + Sync>>,
}

impl std::fmt::Debug for Budget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Budget")
            .field("snapshot", &self.snapshot())
            .field("live", &self.refresh.is_some())
            .finish()
    }
}

impl Budget {
    pub fn new(limit: Resources) -> Self {
        Self {
            account: Arc::new(Mutex::new(Account {
                limit,
                used: Resources::default(),
                peak_used: Resources::default(),
                active_leases: 0,
                refusals: 0,
                unallocated: BTreeMap::new(),
                next_lease: 0,
            })),
            refresh: None,
        }
    }

    pub(crate) fn with_headroom(
        mut self,
        refresh: impl Fn(Resources) -> MemoryHeadroom + Send + Sync + 'static,
    ) -> Self {
        self.refresh = Some(Arc::new(refresh));
        self
    }

    pub fn try_reserve(&self, amount: Resources) -> Result<Lease, ResourceError> {
        self.try_reserve_observed(amount)
            .map_err(|failure| failure.error)
    }

    pub(crate) fn try_reserve_observed(
        &self,
        amount: Resources,
    ) -> Result<Lease, Box<ReservationFailure>> {
        let mut account = self.account.lock().unwrap();
        let headroom = self
            .refresh
            .as_ref()
            .map_or_else(MemoryHeadroom::default, |probe| probe(amount));
        account.measure(&headroom);
        if amount.memory > account.limit.memory
            || amount.disk > account.limit.disk
            || amount.shared > account.limit.shared
        {
            account.refusals = account.refusals.saturating_add(1);
            return Err(Box::new(ReservationFailure {
                error: ResourceError::TooLarge,
                limit: account.limit,
                used: account.used,
                headroom,
            }));
        }
        if amount.memory > account.limit.memory - account.used.memory
            || amount.disk > account.limit.disk - account.used.disk
            || amount.shared > account.limit.shared - account.used.shared
        {
            account.refusals = account.refusals.saturating_add(1);
            return Err(Box::new(ReservationFailure {
                error: ResourceError::Busy,
                limit: account.limit,
                used: account.used,
                headroom,
            }));
        }
        account.used.memory += amount.memory;
        account.used.disk += amount.disk;
        account.used.shared += amount.shared;
        account.peak_used.shared = account.peak_used.shared.max(account.used.shared);
        account.peak_used.memory = account.peak_used.memory.max(account.used.memory);
        account.peak_used.disk = account.peak_used.disk.max(account.used.disk);
        account.active_leases += 1;
        let id = account.next_lease;
        account.next_lease += 1;
        account.unallocated.insert(id, amount);
        Ok(Lease {
            account: Arc::clone(&self.account),
            amount,
            id,
        })
    }

    pub fn used(&self) -> Resources {
        self.account.lock().unwrap().used
    }

    pub fn limit(&self) -> Resources {
        self.account.lock().unwrap().limit
    }

    pub fn available(&self) -> Resources {
        let a = self.account.lock().unwrap();
        Resources {
            memory: a.limit.memory.saturating_sub(a.used.memory),
            disk: a.limit.disk.saturating_sub(a.used.disk),
            shared: a.limit.shared.saturating_sub(a.used.shared),
        }
    }

    pub fn promised(&self) -> Resources {
        let account = self.account.lock().unwrap();
        account
            .unallocated
            .values()
            .fold(Resources::default(), |sum, part| Resources {
                memory: sum.memory.saturating_add(part.memory),
                disk: sum.disk.saturating_add(part.disk),
                shared: sum.shared.saturating_add(part.shared),
            })
    }

    pub fn peak_used(&self) -> Resources {
        self.account.lock().unwrap().peak_used
    }

    pub fn snapshot(&self) -> BudgetSnapshot {
        self.account.lock().unwrap().snapshot()
    }
}

impl Account {
    fn measure(&mut self, headroom: &MemoryHeadroom) {
        let promised = |part: fn(&Resources) -> u64| {
            self.unallocated
                .values()
                .map(part)
                .fold(0, u64::saturating_add)
        };
        let (mut memory, mut shared) = (promised(|r| r.memory), promised(|r| r.shared));
        if headroom.is_one_pool {
            memory = memory.saturating_add(shared);
            shared = memory;
        }
        if let Some(free) = headroom.memory {
            self.limit.memory = self.used.memory.saturating_add(free.saturating_sub(memory));
        }
        if let Some(free) = headroom.shared {
            self.limit.shared = self
                .used
                .shared
                .saturating_add(free.saturating_sub(shared))
                .min(headroom.most_shared.unwrap_or(u64::MAX))
                .max(self.used.shared);
        }
    }

    fn snapshot(&self) -> BudgetSnapshot {
        BudgetSnapshot {
            limit: self.limit,
            used: self.used,
            peak_used: self.peak_used,
            active_leases: self.active_leases,
            refusals: self.refusals,
        }
    }
}

#[derive(Debug)]
pub struct Lease {
    account: Arc<Mutex<Account>>,
    amount: Resources,
    id: u64,
}

impl Lease {
    pub fn shrink(&mut self, memory: u64) {
        let freed = self.amount.memory.saturating_sub(memory);
        self.amount.memory -= freed;
        let mut account = self.account.lock().unwrap();
        account.used.memory -= freed;
        if let Some(unallocated) = account.unallocated.get_mut(&self.id) {
            unallocated.memory = unallocated.memory.min(self.amount.memory);
        }
    }

    pub fn shrink_shared(&mut self, shared: u64) {
        let freed = self.amount.shared.saturating_sub(shared);
        self.amount.shared -= freed;
        let mut account = self.account.lock().unwrap();
        account.used.shared -= freed;
        if let Some(unallocated) = account.unallocated.get_mut(&self.id) {
            unallocated.shared = unallocated.shared.min(self.amount.shared);
        }
    }

    pub fn mark_allocated(&self) {
        self.account.lock().unwrap().unallocated.remove(&self.id);
    }

    pub(crate) fn mark_memory_allocated(&self) {
        if let Some(unallocated) = self.account.lock().unwrap().unallocated.get_mut(&self.id) {
            unallocated.memory = 0;
        }
    }

    pub(crate) fn mark_shared_allocated(&self, shared: u64) {
        if let Some(unallocated) = self.account.lock().unwrap().unallocated.get_mut(&self.id) {
            unallocated.shared = self.amount.shared.saturating_sub(shared);
        }
    }

    pub fn amount(&self) -> Resources {
        self.amount
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut a = self.account.lock().unwrap();
        a.used.memory -= self.amount.memory;
        a.used.disk -= self.amount.disk;
        a.used.shared -= self.amount.shared;
        a.active_leases = a.active_leases.saturating_sub(1);
        a.unallocated.remove(&self.id);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostMemorySnapshot {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub unified_memory: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessMemoryUsage {
    pub current_rss_bytes: Option<u64>,
    pub peak_rss_bytes: u64,
    pub phys_footprint_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryPolicy {
    pub host_fraction: f64,
    pub gpu_fraction: f64,
    pub safety_reserve_bytes: u64,
}

impl Default for MemoryPolicy {
    fn default() -> Self {
        Self {
            host_fraction: 0.60,
            gpu_fraction: 0.70,
            safety_reserve_bytes: 256 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComputedMemoryBudgets {
    pub host_budget_bytes: u64,
    pub gpu_budget_bytes: u64,
    pub combined_unified_cap_bytes: Option<u64>,
    pub shared_memory_pool: bool,
}

impl MemoryPolicy {
    pub fn compute_budgets(
        &self,
        host: &HostMemorySnapshot,
        discrete_vram_bytes: Option<u64>,
    ) -> ComputedMemoryBudgets {
        let host_frac = self.host_fraction.clamp(0.05, 0.90);
        let gpu_frac = self.gpu_fraction.clamp(0.05, 0.90);
        let usable_host = host
            .available_bytes
            .saturating_sub(self.safety_reserve_bytes);
        let host_cap = ((usable_host as f64) * host_frac) as u64;
        if host.unified_memory || discrete_vram_bytes.is_none() {
            let shared_gpu_cap = ((usable_host as f64) * gpu_frac) as u64;
            let combined = host_cap.min(shared_gpu_cap);
            ComputedMemoryBudgets {
                host_budget_bytes: host_cap,
                gpu_budget_bytes: combined,
                combined_unified_cap_bytes: Some(combined),
                shared_memory_pool: true,
            }
        } else {
            let vram = discrete_vram_bytes.unwrap_or(0);
            let gpu_cap = ((vram as f64) * gpu_frac) as u64;
            ComputedMemoryBudgets {
                host_budget_bytes: host_cap,
                gpu_budget_bytes: gpu_cap,
                combined_unified_cap_bytes: None,
                shared_memory_pool: false,
            }
        }
    }
}

pub fn host_memory_snapshot() -> std::io::Result<HostMemorySnapshot> {
    #[cfg(target_os = "macos")]
    {
        let total = sysctl_u64(b"hw.memsize\0")?;
        let page_size = sysctl_u64(b"hw.pagesize\0").unwrap_or(16384);
        let available = macos_available_memory_bytes(page_size).unwrap_or(total / 2);
        Ok(HostMemorySnapshot {
            total_bytes: total,
            available_bytes: available.min(total),
            unified_memory: cfg!(target_arch = "aarch64"),
        })
    }
    #[cfg(target_os = "linux")]
    {
        let text = fs::read_to_string("/proc/meminfo")?;
        let mut total = None;
        let mut avail = None;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total = parse_kib_field(rest);
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail = parse_kib_field(rest);
            }
        }
        let total_bytes = total.ok_or_else(|| std::io::Error::other("MemTotal missing"))?;
        let available_bytes = avail.unwrap_or(total_bytes / 2).min(total_bytes);
        Ok(HostMemorySnapshot {
            total_bytes,
            available_bytes,
            unified_memory: false,
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "host memory inspection is unavailable on this platform",
        ))
    }
}

#[cfg(unix)]
pub fn process_cpu_time() -> std::io::Result<std::time::Duration> {
    [libc::RUSAGE_SELF, libc::RUSAGE_CHILDREN]
        .into_iter()
        .map(|who| {
            let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
            if unsafe { libc::getrusage(who, &mut usage) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok([usage.ru_utime, usage.ru_stime]
                .into_iter()
                .map(|time| {
                    std::time::Duration::from_secs(time.tv_sec.max(0) as u64)
                        + std::time::Duration::from_micros(time.tv_usec.max(0) as u64)
                })
                .sum::<std::time::Duration>())
        })
        .sum()
}

#[cfg(not(unix))]
pub fn process_cpu_time() -> std::io::Result<std::time::Duration> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "processor time is unavailable on this platform",
    ))
}

pub fn process_memory_usage() -> std::io::Result<ProcessMemoryUsage> {
    #[cfg(unix)]
    {
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        #[cfg(target_os = "macos")]
        let peak_rss_bytes = usage.ru_maxrss.max(0) as u64;
        #[cfg(not(target_os = "macos"))]
        let peak_rss_bytes = (usage.ru_maxrss.max(0) as u64).saturating_mul(1024);

        #[cfg(target_os = "macos")]
        let (current_rss_bytes, phys_footprint_bytes) = macos_current_rusage_info();
        #[cfg(target_os = "linux")]
        let (current_rss_bytes, phys_footprint_bytes) = (linux_current_rss_bytes(), None);
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let (current_rss_bytes, phys_footprint_bytes) = (None, None);

        Ok(ProcessMemoryUsage {
            current_rss_bytes,
            peak_rss_bytes,
            phys_footprint_bytes,
        })
    }
    #[cfg(not(unix))]
    {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "process memory inspection is unavailable on this platform",
        ))
    }
}

pub fn available_disk_bytes(path: impl AsRef<Path>) -> std::io::Result<u64> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(path.as_ref().as_os_str().as_bytes())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in path"))?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = path
            .as_ref()
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut available: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(available)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "disk space inspection is unavailable on this platform",
        ))
    }
}

#[cfg(target_os = "macos")]
fn sysctl_u64(name_nul: &[u8]) -> std::io::Result<u64> {
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let rc = unsafe {
        libc::sysctlbyname(
            name_nul.as_ptr().cast(),
            (&mut value as *mut u64).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(value)
}

#[cfg(target_os = "macos")]
fn macos_available_memory_bytes(page_size: u64) -> Option<u64> {
    static HOST: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    #[repr(C)]
    #[derive(Default)]
    struct VmStatistics64 {
        free_count: u32,
        active_count: u32,
        inactive_count: u32,
        wire_count: u32,
        zero_fill_count: u64,
        reactivations: u64,
        pageins: u64,
        pageouts: u64,
        faults: u64,
        cow_faults: u64,
        lookups: u64,
        hits: u64,
        purges: u64,
        purgeable_count: u32,
        speculative_count: u32,
        decompressions: u64,
        compressions: u64,
        swapins: u64,
        swapouts: u64,
        compressor_page_count: u32,
        throttled_count: u32,
        external_page_count: u32,
        internal_page_count: u32,
        total_uncompressed_pages_in_compressor: u64,
    }
    const HOST_VM_INFO64: i32 = 4;
    unsafe extern "C" {
        fn mach_host_self() -> u32;
        fn host_statistics64(
            host_priv: u32,
            flavor: i32,
            host_info_out: *mut i32,
            host_info_out_cnt: *mut u32,
        ) -> i32;
    }
    let mut stats = VmStatistics64::default();
    let mut count = (std::mem::size_of::<VmStatistics64>() / std::mem::size_of::<i32>()) as u32;
    let kr = unsafe {
        host_statistics64(
            *HOST.get_or_init(|| mach_host_self()),
            HOST_VM_INFO64,
            (&mut stats as *mut VmStatistics64).cast(),
            &mut count,
        )
    };
    if kr != 0 {
        return None;
    }
    let reclaimable_pages = (stats.free_count as u64)
        .saturating_add(stats.inactive_count as u64)
        .saturating_add(stats.speculative_count as u64)
        .saturating_add(stats.purgeable_count as u64);
    Some(reclaimable_pages.saturating_mul(page_size))
}

#[cfg(target_os = "macos")]
fn macos_current_rusage_info() -> (Option<u64>, Option<u64>) {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V4,
            (&mut info as *mut libc::rusage_info_v4).cast(),
        )
    };
    if rc == 0 {
        (Some(info.ri_resident_size), Some(info.ri_phys_footprint))
    } else {
        (None, None)
    }
}

#[cfg(target_os = "linux")]
fn parse_kib_field(rest: &str) -> Option<u64> {
    rest.split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
        .map(|kib| kib.saturating_mul(1024))
}

#[cfg(target_os = "linux")]
fn linux_current_rss_bytes() -> Option<u64> {
    let text = fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return parse_kib_field(rest);
        }
    }
    None
}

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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CacheKey {
    pub source_id: String,
    pub generation: u64,
    pub schema_version: u32,
    pub reader_version: String,
    pub partition: String,
    pub method: String,
    pub precision: String,
}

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

    pub fn limit(&self) -> usize {
        self.limit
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

#[derive(Debug)]
pub struct BudgetedCache<K: Ord + Clone> {
    cache: ByteCache<K>,
    _lease: Lease,
}

impl<K: Ord + Clone> BudgetedCache<K> {
    pub fn new(limit: usize, budget: &Budget) -> Result<Self, ResourceError> {
        let lease = budget.try_reserve(Resources {
            memory: limit as u64,
            disk: 0,
            ..Resources::default()
        })?;
        Ok(Self {
            cache: ByteCache::new(limit),
            _lease: lease,
        })
    }

    pub fn bytes(&self) -> usize {
        self.cache.bytes()
    }

    pub fn limit(&self) -> usize {
        self.cache.limit()
    }

    pub fn get(&mut self, key: &K) -> Option<&[u8]> {
        self.cache.get(key)
    }

    pub fn insert(&mut self, key: K, value: Vec<u8>) -> Result<(), Vec<u8>> {
        self.cache.insert(key, value)
    }
}

#[derive(Debug, Error)]
pub enum SpillError {
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error("insufficient free disk space ({available} bytes free, need {required} bytes)")]
    InsufficientDisk { available: u64, required: u64 },
    #[error("spill write exceeds reserved limit of {limit} bytes")]
    LimitExceeded { limit: u64 },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug)]
pub struct SpillFile {
    path: PathBuf,
    file: File,
    limit: u64,
    written: u64,
    _lease: Lease,
}

impl SpillFile {
    pub fn create(
        dir: impl AsRef<Path>,
        max_bytes: u64,
        budget: &Budget,
    ) -> Result<Self, SpillError> {
        let dir = dir.as_ref();
        if let Ok(avail) = available_disk_bytes(dir)
            && avail < max_bytes
        {
            return Err(SpillError::InsufficientDisk {
                available: avail,
                required: max_bytes,
            });
        }
        let lease = budget.try_reserve(Resources {
            memory: 0,
            disk: max_bytes,
            ..Resources::default()
        })?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = NEXT_SPILL_ID.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(
            "isogaze-spill-{}-{now}-{seq}.bin",
            std::process::id()
        ));
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file = opts.open(&path)?;
        Ok(Self {
            path,
            file,
            limit: max_bytes,
            written: 0,
            _lease: lease,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    pub fn limit(&self) -> u64 {
        self.limit
    }

    pub fn append(&mut self, bytes: &[u8]) -> Result<u64, SpillError> {
        let new_total = self
            .written
            .checked_add(bytes.len() as u64)
            .ok_or(SpillError::LimitExceeded { limit: self.limit })?;
        if new_total > self.limit {
            return Err(SpillError::LimitExceeded { limit: self.limit });
        }
        let offset = self.written;
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(bytes)?;
        self.written = new_total;
        Ok(offset)
    }

    pub fn read_exact_at(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, SpillError> {
        let end = offset
            .checked_add(len as u64)
            .ok_or(SpillError::LimitExceeded { limit: self.limit })?;
        if end > self.written {
            return Err(SpillError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "spill read past written length",
            )));
        }
        self.file.seek(SeekFrom::Start(offset))?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(len).map_err(|_| {
            SpillError::Io(std::io::Error::new(
                std::io::ErrorKind::OutOfMemory,
                "spill read allocation failed",
            ))
        })?;
        buf.resize(len, 0);
        self.file.read_exact(&mut buf)?;
        Ok(buf)
    }
}

impl Drop for SpillFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug, Clone)]
pub struct SharedCancellationGroup {
    inner: Arc<Mutex<SharedCancelState>>,
    upstream: CancellationToken,
}

#[derive(Debug)]
struct SharedCancelState {
    active_consumers: usize,
}

#[derive(Debug)]
pub struct ConsumerCancellation {
    inner: Arc<Mutex<SharedCancelState>>,
    upstream: CancellationToken,
    consumer: CancellationToken,
    settled: bool,
}

impl SharedCancellationGroup {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(SharedCancelState {
                active_consumers: 0,
            })),
            upstream: CancellationToken::default(),
        }
    }

    pub fn upstream_token(&self) -> &CancellationToken {
        &self.upstream
    }

    pub fn active_consumers(&self) -> usize {
        self.inner.lock().unwrap().active_consumers
    }

    pub fn register_consumer(&self) -> ConsumerCancellation {
        let mut state = self.inner.lock().unwrap();
        state.active_consumers += 1;
        ConsumerCancellation {
            inner: Arc::clone(&self.inner),
            upstream: self.upstream.clone(),
            consumer: CancellationToken::default(),
            settled: false,
        }
    }
}

impl Default for SharedCancellationGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsumerCancellation {
    pub fn token(&self) -> &CancellationToken {
        &self.consumer
    }

    pub fn is_cancelled(&self) -> bool {
        self.consumer.is_cancelled()
    }

    pub fn cancel(&mut self) {
        if self.settled {
            return;
        }
        self.settled = true;
        self.consumer.cancel();
        let mut state = self.inner.lock().unwrap();
        state.active_consumers = state.active_consumers.saturating_sub(1);
        if state.active_consumers == 0 {
            self.upstream.cancel();
        }
    }

    pub fn complete(mut self) {
        if !self.settled {
            self.settled = true;
            let mut state = self.inner.lock().unwrap();
            state.active_consumers = state.active_consumers.saturating_sub(1);
        }
    }
}

impl Drop for ConsumerCancellation {
    fn drop(&mut self) {
        if !self.settled {
            self.cancel();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainmentMode {
    ProcessGroup,
    NoFork,
    PlatformStrongest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainmentPolicy {
    pub mode: ContainmentMode,
    pub grace_period: Duration,
    pub poll_interval: Duration,
}

impl Default for ContainmentPolicy {
    fn default() -> Self {
        Self {
            mode: ContainmentMode::ProcessGroup,
            grace_period: Duration::from_secs(2),
            poll_interval: Duration::from_millis(2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisedOutcome {
    Exited(ExitStatus),
    Cancelled {
        escalated_to_kill: bool,
        stop_elapsed: Duration,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformContainmentCapabilities {
    pub os: &'static str,
    pub process_group_termination: bool,
    pub graceful_term_then_kill: bool,
    pub rlimit_file_size: bool,
    pub no_fork_sandbox: bool,
    pub parent_death_signal: bool,
    pub rlimit_address_space: bool,
    pub cgroup_or_job_object: bool,
    pub notes: &'static str,
}

pub fn platform_containment_capabilities() -> PlatformContainmentCapabilities {
    #[cfg(target_os = "macos")]
    {
        PlatformContainmentCapabilities {
            os: "macos",
            process_group_termination: true,
            graceful_term_then_kill: true,
            rlimit_file_size: true,
            no_fork_sandbox: Path::new("/usr/bin/sandbox-exec").is_file(),
            parent_death_signal: false,
            rlimit_address_space: false,
            cgroup_or_job_object: false,
            notes: "macOS enforces PGID termination, SIGTERM->SIGKILL grace escalation, RLIMIT_FSIZE, and optional sandbox-exec no-fork; kernel rejects virtual-memory RLIMIT_AS/ulimit -v and has no Linux cgroup or Windows Job Object.",
        }
    }
    #[cfg(target_os = "linux")]
    {
        PlatformContainmentCapabilities {
            os: "linux",
            process_group_termination: true,
            graceful_term_then_kill: true,
            rlimit_file_size: true,
            no_fork_sandbox: false,
            parent_death_signal: true,
            rlimit_address_space: true,
            cgroup_or_job_object: false,
            notes: "Linux enforces PGID termination, SIGTERM->SIGKILL grace escalation, RLIMIT_FSIZE, PR_SET_PDEATHSIG, and RLIMIT_AS; unprivileged cgroup v2 memory limits require systemd/delegated cgroup setup.",
        }
    }
    #[cfg(target_os = "windows")]
    {
        PlatformContainmentCapabilities {
            os: "windows",
            process_group_termination: false,
            graceful_term_then_kill: false,
            rlimit_file_size: false,
            no_fork_sandbox: false,
            parent_death_signal: false,
            rlimit_address_space: false,
            cgroup_or_job_object: false,
            notes: "Windows Job Object (JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE + process memory limit) containment is not implemented yet; adapter supervision returns Unsupported.",
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        PlatformContainmentCapabilities {
            os: std::env::consts::OS,
            process_group_termination: cfg!(unix),
            graceful_term_then_kill: cfg!(unix),
            rlimit_file_size: cfg!(unix),
            no_fork_sandbox: false,
            parent_death_signal: false,
            rlimit_address_space: false,
            cgroup_or_job_object: false,
            notes: "Generic platform: Unix PGID termination when cfg(unix), otherwise Unsupported.",
        }
    }
}

#[cfg(unix)]
pub fn supervise_adapter(
    command: &mut Command,
    cancellation: &CancellationToken,
) -> std::io::Result<Option<ExitStatus>> {
    let policy = ContainmentPolicy {
        mode: ContainmentMode::ProcessGroup,
        grace_period: Duration::ZERO,
        poll_interval: Duration::from_millis(2),
    };
    match supervise_adapter_with_policy(command, cancellation, policy)? {
        SupervisedOutcome::Exited(status) => Ok(Some(status)),
        SupervisedOutcome::Cancelled { .. } => Ok(None),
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

#[derive(Debug, Clone, Copy)]
pub struct SupervisedExit {
    pub status: Option<ExitStatus>,
    pub peak_footprint: Option<u64>,
    pub over_limit: bool,
}

pub fn supervise_adapter_measured(
    command: &mut Command,
    cancellation: &CancellationToken,
    memory_limit: Option<u64>,
) -> std::io::Result<SupervisedExit> {
    let policy = ContainmentPolicy {
        mode: ContainmentMode::ProcessGroup,
        grace_period: Duration::ZERO,
        poll_interval: Duration::from_millis(2),
    };
    supervise_adapter_exit(command, cancellation, policy, memory_limit)
}

pub fn supervise_filesystem_process(
    program: &Path,
    filesystem: &FilesystemConfinement,
    cancellation: &CancellationToken,
    policy: ContainmentPolicy,
    memory_limit: Option<u64>,
    configure: impl FnOnce(&mut Command) -> std::io::Result<()>,
) -> std::io::Result<SupervisedExit> {
    let mut command = filesystem.command(program)?;
    configure(&mut command)?;
    supervise_adapter_exit(&mut command, cancellation, policy, memory_limit)
}

pub fn supervise_filesystem_process_with_io(
    program: &Path,
    filesystem: &FilesystemConfinement,
    cancellation: &CancellationToken,
    policy: ContainmentPolicy,
    memory_limit: Option<u64>,
    configure: impl FnOnce(&mut Command) -> std::io::Result<()>,
    configure_io: impl FnOnce(&mut Command),
) -> std::io::Result<SupervisedExit> {
    let mut command = filesystem.command(program)?;
    configure(&mut command)?;
    supervise_process_with_io(
        &mut command,
        cancellation,
        policy,
        memory_limit,
        configure_io,
    )
    .map(SupervisedExit::from)
}

fn supervise_adapter_exit(
    command: &mut Command,
    cancellation: &CancellationToken,
    policy: ContainmentPolicy,
    memory_limit: Option<u64>,
) -> std::io::Result<SupervisedExit> {
    supervise_adapter_with_policy_measured(command, cancellation, policy, memory_limit)
        .map(SupervisedExit::from)
}

impl From<MeasuredOutcome> for SupervisedExit {
    fn from(measured: MeasuredOutcome) -> Self {
        Self {
            status: match measured.outcome {
                SupervisedOutcome::Exited(status) => Some(status),
                SupervisedOutcome::Cancelled { .. } => None,
            },
            peak_footprint: measured.peak_footprint,
            over_limit: measured.over_limit,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MeasuredOutcome {
    pub outcome: SupervisedOutcome,
    pub peak_footprint: Option<u64>,
    pub over_limit: bool,
}

#[cfg(not(unix))]
pub fn supervise_process_with_io(
    _command: &mut Command,
    _cancellation: &CancellationToken,
    _policy: ContainmentPolicy,
    _memory_limit: Option<u64>,
    _configure_io: impl FnOnce(&mut Command),
) -> std::io::Result<MeasuredOutcome> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "adapter process-tree isolation is unavailable on this platform",
    ))
}

#[cfg(unix)]
pub fn supervise_adapter_with_policy(
    command: &mut Command,
    cancellation: &CancellationToken,
    policy: ContainmentPolicy,
) -> std::io::Result<SupervisedOutcome> {
    Ok(supervise_adapter_with_policy_measured(command, cancellation, policy, None)?.outcome)
}

pub fn supervise_adapter_with_policy_measured(
    command: &mut Command,
    cancellation: &CancellationToken,
    policy: ContainmentPolicy,
    memory_limit: Option<u64>,
) -> std::io::Result<MeasuredOutcome> {
    supervise_process_with_io(command, cancellation, policy, memory_limit, |_| {})
}

#[cfg(unix)]
pub fn supervise_process_with_io(
    command: &mut Command,
    cancellation: &CancellationToken,
    policy: ContainmentPolicy,
    memory_limit: Option<u64>,
    configure_io: impl FnOnce(&mut Command),
) -> std::io::Result<MeasuredOutcome> {
    use crate::footprint;
    use std::os::unix::process::CommandExt;

    if memory_limit.is_some() && !footprint::sampling_available() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "worker memory limits cannot be enforced on this platform",
        ));
    }

    if policy.mode == ContainmentMode::NoFork {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "use supervise_adapter_no_fork for macOS sandbox-exec no-fork mode",
        ));
    }
    if cancellation.is_cancelled() {
        return Ok(MeasuredOutcome {
            outcome: SupervisedOutcome::Cancelled {
                escalated_to_kill: false,
                stop_elapsed: Duration::ZERO,
            },
            peak_footprint: None,
            over_limit: false,
        });
    }

    #[cfg(target_os = "linux")]
    unsafe {
        command.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_io(command);
    let mut child = command.spawn()?;
    let group =
        i32::try_from(child.id()).map_err(|_| std::io::Error::other("child PID out of range"))?;
    let signal_group = |sig: libc::c_int| -> std::io::Result<()> {
        let result = unsafe { libc::kill(-group, sig) };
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
    let poll = policy.poll_interval.max(Duration::from_millis(1));
    let sample_every = Duration::from_millis(10);
    let mut last_sample: Option<Instant> = None;
    let mut peak: Option<u64> = None;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                signal_group(libc::SIGKILL)?;
                return Ok(MeasuredOutcome {
                    outcome: SupervisedOutcome::Exited(status),
                    peak_footprint: peak,
                    over_limit: false,
                });
            }
            Ok(None) => {}
            Err(error) => {
                let _ = signal_group(libc::SIGKILL);
                let _ = child.wait();
                return Err(error);
            }
        }
        if last_sample.is_none_or(|at| at.elapsed() >= sample_every)
            && let Some(sample) = footprint::sample_group(group)
        {
            last_sample = Some(Instant::now());
            let observed = sample.observed();
            peak = Some(peak.map_or(observed, |p| p.max(observed)));
            if memory_limit.is_some_and(|limit| observed > limit) {
                let cancel_start = Instant::now();
                let killed = signal_group(libc::SIGKILL);
                let waited = child.wait();
                killed?;
                waited?;
                return Ok(MeasuredOutcome {
                    outcome: SupervisedOutcome::Cancelled {
                        escalated_to_kill: true,
                        stop_elapsed: cancel_start.elapsed(),
                    },
                    peak_footprint: peak,
                    over_limit: true,
                });
            }
        }
        if cancellation.is_cancelled() {
            let cancel_start = Instant::now();
            let mut escalated = false;
            if !policy.grace_period.is_zero() {
                let _ = signal_group(libc::SIGTERM);
                let deadline = cancel_start + policy.grace_period;
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => {
                            let _ = signal_group(libc::SIGKILL);
                            return Ok(MeasuredOutcome {
                                outcome: SupervisedOutcome::Cancelled {
                                    escalated_to_kill: false,
                                    stop_elapsed: cancel_start.elapsed(),
                                },
                                peak_footprint: peak,
                                over_limit: false,
                            });
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                    if Instant::now() >= deadline {
                        escalated = true;
                        break;
                    }
                    thread::sleep(poll);
                }
            } else {
                escalated = true;
            }
            let killed = signal_group(libc::SIGKILL);
            let waited = child.wait();
            killed?;
            waited?;
            return Ok(MeasuredOutcome {
                outcome: SupervisedOutcome::Cancelled {
                    escalated_to_kill: escalated,
                    stop_elapsed: cancel_start.elapsed(),
                },
                peak_footprint: peak,
                over_limit: false,
            });
        }
        thread::sleep(poll);
    }
}

#[cfg(not(unix))]
pub fn supervise_adapter_with_policy(
    _command: &mut Command,
    _cancellation: &CancellationToken,
    _policy: ContainmentPolicy,
) -> std::io::Result<SupervisedOutcome> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "adapter process-tree isolation is unavailable on this platform",
    ))
}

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
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

pub fn try_alloc_bytes(len: usize, fault_limit: Option<usize>) -> Result<Vec<u8>, StreamError> {
    if fault_limit.is_some_and(|limit| len > limit) {
        return Err(StreamError::Allocation);
    }
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| StreamError::Allocation)?;
    if buffer.capacity() > len {
        return Err(StreamError::Allocation);
    }
    buffer.resize(len, 0);
    Ok(buffer)
}

pub fn stream_file_range<F>(
    file: &mut std::fs::File,
    range: Range<u64>,
    chunk_bytes: usize,
    budget: &Budget,
    cancellation: &CancellationToken,
    consume: F,
) -> Result<u64, StreamError>
where
    F: FnMut(u64, &[u8]) -> std::io::Result<()>,
{
    stream_file_range_with_fault_limit(
        file,
        range,
        chunk_bytes,
        budget,
        cancellation,
        None,
        consume,
    )
}

pub fn stream_file_range_with_fault_limit<F>(
    file: &mut std::fs::File,
    range: Range<u64>,
    chunk_bytes: usize,
    budget: &Budget,
    cancellation: &CancellationToken,
    alloc_fault_limit: Option<usize>,
    mut consume: F,
) -> Result<u64, StreamError>
where
    F: FnMut(u64, &[u8]) -> std::io::Result<()>,
{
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
    let mut buffer = try_alloc_bytes(buffer_bytes, alloc_fault_limit)?;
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

#[cfg(target_os = "macos")]
pub fn supervise_adapter_no_fork_with_policy(
    program: &std::ffi::OsStr,
    args: &[&std::ffi::OsStr],
    cancellation: &CancellationToken,
    grace_period: Duration,
) -> std::io::Result<SupervisedOutcome> {
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command
        .arg("-p")
        .arg("(version 1)(allow default)(deny process-fork)")
        .arg(program)
        .args(args);
    supervise_adapter_with_policy(
        &mut command,
        cancellation,
        ContainmentPolicy {
            mode: ContainmentMode::ProcessGroup,
            grace_period,
            poll_interval: Duration::from_millis(2),
        },
    )
}
