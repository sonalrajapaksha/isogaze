use crate::{
    Dataset,
    catalog::catalog_vtu_ascii,
    graph::CancellationToken,
    resources::{
        Budget, HostMemorySnapshot, Lease, MemoryHeadroom, MemoryPolicy, ResourceError, Resources,
        host_memory_snapshot,
    },
    vtk_series::{SeriesError, catalog_vtu_series},
    vtk_xml::VtkXmlError,
};
use std::{
    fmt,
    mem::size_of_val,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use thiserror::Error;

#[cfg(test)]
#[path = "admission_tests.rs"]
mod tests;

pub const ENV_MEMORY_BUDGET: &str = "ISOGAZE_MEMORY_BUDGET_BYTES";
pub const ENV_STAGING_BUDGET: &str = "ISOGAZE_STAGING_BUDGET_BYTES";
pub const ENV_SHARED_BUDGET: &str = "ISOGAZE_SHARED_BUDGET_BYTES";

const MEMORY_PERCENT: u64 = 60;
const SHARED_PERCENT: u64 = 70;
const STAGING_PERCENT: u64 = 50;
const FALLBACK_HOST_MEMORY: u64 = 4 * 1024 * 1024 * 1024;
const FIXED_DECODE_OVERHEAD: u64 = 16 * 1024 * 1024;
const FRAMEBUFFER_ALLOWANCE: u64 = 32 * 1024 * 1024;
const FIRST_PICTURE_SHARE: u64 = 192 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    Memory,
    Staging,
    Shared,
}

impl fmt::Display for Dimension {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Memory => "decode memory",
            Self::Staging => "staging disk",
            Self::Shared => "renderer/shared memory",
        })
    }
}

#[derive(Debug, Error)]
pub enum AdmissionError {
    #[error(
        "refused: {what} needs {requested} bytes of {dimension} but only {available} bytes are available ({held} held by open sources, {limit} total); the current source was left unchanged{help}",
        available = limit.saturating_sub(*held),
        help = memory_retry(*host_free)
    )]
    Refused {
        what: String,
        dimension: Dimension,
        requested: u64,
        limit: u64,
        held: u64,
        host_free: Option<u64>,
    },
    #[error("cannot size {path}: {reason}")]
    Estimate { path: PathBuf, reason: String },
    #[error(transparent)]
    Vtu(#[from] VtkXmlError),
    #[error(transparent)]
    Series(#[from] SeriesError),
    #[error("request cancelled")]
    Cancelled,
}

fn memory_retry(host_free: Option<u64>) -> String {
    host_free.map_or_else(String::new, |bytes| {
        format!(". System memory free now: {bytes} bytes. Close other apps and try again")
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceEstimate {
    pub points: u64,
    pub cells: u64,
    pub file_bytes: u64,
}

impl SourceEstimate {
    pub fn from_dataset(dataset: &Dataset) -> Self {
        let field_bytes: u64 = dataset
            .fields
            .iter()
            .map(|f| (f.values.len() as u64).saturating_mul(8))
            .sum();
        Self {
            points: dataset.points.len() as u64,
            cells: dataset.cells.types.len() as u64,
            file_bytes: field_bytes,
        }
    }

    pub fn decode_memory(self) -> u64 {
        self.points
            .saturating_mul(128)
            .saturating_add(self.cells.saturating_mul(256))
            .saturating_add(self.file_bytes)
            .saturating_add(FIXED_DECODE_OVERHEAD)
    }

    pub fn render_shared(self) -> u64 {
        self.points
            .saturating_mul(64)
            .saturating_add(self.cells.saturating_mul(256))
            .saturating_add(FRAMEBUFFER_ALLOWANCE)
    }

    pub fn first_picture(self) -> u64 {
        self.render_shared().min(FIRST_PICTURE_SHARE)
    }
}

#[derive(Debug)]
pub struct SourceAdmission {
    pub reserved: Resources,
    leases: Mutex<Vec<Lease>>,
    shown: Mutex<u64>,
}

impl SourceAdmission {
    fn holding(lease: Lease) -> Self {
        Self {
            reserved: lease.amount(),
            leases: Mutex::new(vec![lease]),
            shown: Mutex::default(),
        }
    }

    pub fn use_for_picture(&self, bytes: u64) {
        let mut unused = self.picture_share().saturating_sub(bytes);
        for lease in self.leases.lock().unwrap().iter_mut().rev() {
            let shared = lease.amount().shared;
            let returned = shared.min(unused);
            lease.shrink_shared(shared - returned);
            unused -= returned;
        }
        self.change_shown(|shown| shown.saturating_add(bytes));
    }

    pub fn picture_share(&self) -> u64 {
        self.holds().shared
    }

    pub fn holds(&self) -> Resources {
        self.leases.lock().unwrap().iter().map(Lease::amount).fold(
            Resources::default(),
            |sum, part| Resources {
                memory: sum.memory + part.memory,
                disk: sum.disk + part.disk,
                shared: sum.shared + part.shared,
            },
        )
    }

    pub fn picture_was_released(&self, bytes: u64) {
        self.change_shown(|shown| shown.saturating_sub(bytes));
    }

    fn change_shown(&self, change: impl FnOnce(u64) -> u64) {
        let mut shown = self.shown.lock().unwrap();
        *shown = change(*shown);
        let mut remaining = *shown;
        for lease in self.leases.lock().unwrap().iter() {
            let part = lease.amount().shared.min(remaining);
            lease.mark_shared_allocated(part);
            remaining -= part;
        }
    }

    pub fn finish_reading<'a>(&mut self, datasets: impl IntoIterator<Item = &'a Dataset>) {
        self.finish_reading_bytes(
            datasets
                .into_iter()
                .map(dataset_storage_bytes)
                .fold(0, u64::saturating_add),
        );
    }

    pub(crate) fn finish_reading_bytes(&mut self, mut remaining: u64) {
        let mut retained = 0;
        for lease in self.leases.get_mut().unwrap() {
            let keep = lease.amount().memory.min(remaining);
            lease.shrink(keep);
            lease.mark_memory_allocated();
            remaining -= keep;
            retained += keep;
        }
        self.reserved.memory = retained;
    }

    pub fn extend(
        &mut self,
        budgets: &ProductBudgets,
        extra: Resources,
        what: &str,
    ) -> Result<(), AdmissionError> {
        let lease = budgets.reserve(extra, what)?;
        self.reserved.memory += extra.memory;
        self.reserved.disk += extra.disk;
        self.reserved.shared += extra.shared;
        self.leases.get_mut().unwrap().push(lease);
        Ok(())
    }
}

fn dataset_storage_bytes(dataset: &Dataset) -> u64 {
    let geometry = size_of_val(dataset.points.as_ref())
        + size_of_val(dataset.cells.types.as_ref())
        + size_of_val(dataset.cells.offsets.as_ref())
        + size_of_val(dataset.cells.connectivity.as_ref());
    dataset.fields.iter().fold(geometry as u64, |bytes, field| {
        let width = crate::formats::value_width(field.values.dtype());
        bytes.saturating_add((field.values.len() * width) as u64)
    })
}

#[derive(Debug, Clone)]
pub struct ProductBudgets {
    budget: Budget,
    host_memory: Option<u64>,
}

#[derive(Clone)]
struct MemoryRefresh {
    probe: Arc<dyn Fn() -> Option<HostMemorySnapshot> + Send + Sync>,
    memory: bool,
    shared: bool,
    is_one_pool: bool,
    unified_device_cap: Option<u64>,
}

impl MemoryRefresh {
    fn sample(&self, amount: Resources) -> MemoryHeadroom {
        let memory = self.memory && amount.memory != 0;
        let shared = self.shared && amount.shared != 0;
        if !(memory || shared) {
            return MemoryHeadroom::default();
        }
        let Some(host) = (self.probe)() else {
            return MemoryHeadroom::default();
        };
        let caps = MemoryPolicy::default().compute_budgets(&host, None);
        let shared_free = self
            .unified_device_cap
            .map_or(caps.gpu_budget_bytes, |_| caps.host_budget_bytes);
        MemoryHeadroom {
            memory: memory.then_some(caps.host_budget_bytes),
            shared: shared.then_some(shared_free),
            most_shared: self.unified_device_cap,
            is_one_pool: self.is_one_pool,
            host_free: Some(host.available_bytes),
        }
    }
}

impl ProductBudgets {
    pub fn with_limits(limits: Resources) -> Self {
        Self {
            budget: Budget::new(limits),
            host_memory: None,
        }
    }

    pub fn with_memory_source(
        limits: Resources,
        probe: impl Fn() -> Option<HostMemorySnapshot> + Send + Sync + 'static,
    ) -> Self {
        let refresh = MemoryRefresh {
            probe: Arc::new(probe),
            memory: true,
            shared: true,
            is_one_pool: true,
            unified_device_cap: None,
        };
        Self {
            budget: Budget::new(limits).with_headroom(move |amount| refresh.sample(amount)),
            host_memory: None,
        }
    }

    pub fn detect(staging_root: &Path) -> Result<Self, AdmissionError> {
        Self::detect_config(staging_root, false)
    }

    pub fn detect_live(staging_root: &Path) -> Result<Self, AdmissionError> {
        Self::detect_config(staging_root, true)
    }

    fn detect_config(staging_root: &Path, live: bool) -> Result<Self, AdmissionError> {
        let snapshot = host_memory_snapshot().ok();
        let policy = MemoryPolicy::default();
        let computed = snapshot.map(|host| policy.compute_budgets(&host, None));
        let fallback_memory = FALLBACK_HOST_MEMORY / 100 * MEMORY_PERCENT;
        let fallback_shared = FALLBACK_HOST_MEMORY / 100 * SHARED_PERCENT;
        let host_cap = computed.map_or(fallback_memory, |c| c.host_budget_bytes);
        let gpu = crate::gpu::gpu_info();
        let shared_default = match &gpu {
            Some(gpu) => {
                let pool = gpu.recommended_max_working_set / 100 * SHARED_PERCENT;
                let free = pool.saturating_sub(gpu.current_allocated);
                if gpu.unified_memory {
                    free.min(host_cap)
                } else {
                    free
                }
            }
            None => computed.map_or(fallback_shared, |c| c.gpu_budget_bytes),
        };
        let memory = env_bytes(ENV_MEMORY_BUDGET)?;
        let shared = env_bytes(ENV_SHARED_BUDGET)?;
        let staging = match env_bytes(ENV_STAGING_BUDGET)? {
            Some(v) => v,
            None => crate::resources::available_disk_bytes(staging_root)
                .map_or(0, |free| free / 100 * STAGING_PERCENT),
        };
        let budget = Budget::new(Resources {
            memory: memory.unwrap_or(host_cap),
            disk: staging,
            shared: shared.unwrap_or(shared_default),
        });
        let budget = if live {
            let is_one_pool = gpu.as_ref().is_none_or(|gpu| gpu.unified_memory);
            let refresh = MemoryRefresh {
                probe: Arc::new(|| host_memory_snapshot().ok()),
                memory: memory.is_none(),
                shared: shared.is_none() && is_one_pool,
                is_one_pool,
                unified_device_cap: gpu
                    .filter(|gpu| gpu.unified_memory)
                    .map(|gpu| gpu.recommended_max_working_set / 100 * SHARED_PERCENT),
            };
            budget.with_headroom(move |amount| refresh.sample(amount))
        } else {
            budget
        };
        Ok(Self {
            budget,
            host_memory: snapshot.map(|h| h.total_bytes),
        })
    }

    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    pub fn limits(&self) -> Resources {
        self.budget.limit()
    }

    pub fn held(&self) -> Resources {
        self.budget.used()
    }

    pub fn host_memory(&self) -> Option<u64> {
        self.host_memory
    }

    pub fn reserve(&self, amount: Resources, what: &str) -> Result<Lease, AdmissionError> {
        self.budget.try_reserve_observed(amount).map_err(|failure| {
            let limit = failure.limit;
            let held = failure.used;
            let (dimension, requested, limit, held) = if amount.memory > limit.memory - held.memory
            {
                (Dimension::Memory, amount.memory, limit.memory, held.memory)
            } else if amount.disk > limit.disk - held.disk {
                (Dimension::Staging, amount.disk, limit.disk, held.disk)
            } else {
                (Dimension::Shared, amount.shared, limit.shared, held.shared)
            };
            match failure.error {
                ResourceError::Cancelled => AdmissionError::Cancelled,
                _ => AdmissionError::Refused {
                    what: what.to_string(),
                    dimension,
                    requested,
                    limit,
                    held,
                    host_free: failure.headroom.host_free.filter(|_| match dimension {
                        Dimension::Memory => failure.headroom.memory.is_some(),
                        Dimension::Shared => failure.headroom.shared.is_some(),
                        Dimension::Staging => false,
                    }),
                },
            }
        })
    }

    pub fn admit_resources(
        &self,
        request: Resources,
        what: &str,
    ) -> Result<SourceAdmission, AdmissionError> {
        self.reserve(request, what).map(SourceAdmission::holding)
    }

    pub fn admit_estimate(
        &self,
        estimate: SourceEstimate,
        copies: u64,
        what: &str,
    ) -> Result<SourceAdmission, AdmissionError> {
        let request = Resources {
            memory: estimate.decode_memory().saturating_mul(copies),
            disk: 0,
            shared: estimate.first_picture(),
        };
        self.reserve(request, what).map(SourceAdmission::holding)
    }

    pub fn admit_decode(
        &self,
        estimate: SourceEstimate,
        what: &str,
    ) -> Result<SourceAdmission, AdmissionError> {
        self.admit_resources(
            Resources {
                memory: estimate.decode_memory(),
                ..Resources::default()
            },
            what,
        )
    }

    pub fn admit_vtu(&self, path: &Path) -> Result<SourceAdmission, AdmissionError> {
        let estimate = vtu_estimate(path)?;
        self.admit_estimate(estimate, 1, &path.display().to_string())
    }

    pub fn admit_pvd_series(&self, path: &Path) -> Result<SourceAdmission, AdmissionError> {
        let catalog = catalog_vtu_series(path)?;
        let request = pvd_series_request(path, &catalog)?;
        self.admit_resources(request, &path.display().to_string())
    }

    pub fn admit_pvd_frame(&self, path: &Path) -> Result<SourceAdmission, AdmissionError> {
        let catalog = catalog_vtu_series(path)?;
        let estimate = pvd_frame_estimate(path, &catalog)?;
        self.admit_estimate(estimate, 1, &path.display().to_string())
    }

    pub fn admit_render(
        &self,
        dataset: &Dataset,
        what: &str,
    ) -> Result<SourceAdmission, AdmissionError> {
        let request = Resources {
            shared: SourceEstimate::from_dataset(dataset).render_shared(),
            ..Resources::default()
        };
        self.reserve(request, what).map(SourceAdmission::holding)
    }

    pub fn check_cancelled(token: &CancellationToken) -> Result<(), AdmissionError> {
        if token.is_cancelled() {
            Err(AdmissionError::Cancelled)
        } else {
            Ok(())
        }
    }
}

fn vtu_estimate(path: &Path) -> Result<SourceEstimate, AdmissionError> {
    let file_bytes = std::fs::metadata(path)
        .map_err(|source| VtkXmlError::Io {
            path: path.to_path_buf(),
            source,
        })?
        .len();
    let catalog = catalog_vtu_ascii(path)?;
    Ok(SourceEstimate {
        points: catalog.number_of_points as u64,
        cells: catalog.number_of_cells as u64,
        file_bytes,
    })
}

fn pvd_frame_estimate(
    path: &Path,
    catalog: &crate::vtk_series::PvdCatalog,
) -> Result<SourceEstimate, AdmissionError> {
    let first = catalog
        .frames
        .first()
        .ok_or_else(|| AdmissionError::Estimate {
            path: path.to_path_buf(),
            reason: "series has no frames".into(),
        })?;
    let file_bytes = std::fs::metadata(&first.resolved_path)
        .map_err(|source| SeriesError::Io {
            path: first.resolved_path.clone(),
            source,
        })?
        .len();
    Ok(SourceEstimate {
        points: catalog.reference_frame.number_of_points as u64,
        cells: catalog.reference_frame.number_of_cells as u64,
        file_bytes,
    })
}

const RETAINED_POINT_BYTES: u64 = 24;
const RETAINED_FIELD_VALUE_BYTES: u64 = 8;

fn pvd_series_request(
    path: &Path,
    catalog: &crate::vtk_series::PvdCatalog,
) -> Result<Resources, AdmissionError> {
    let reference = &catalog.reference_frame;
    if catalog.frames.is_empty() {
        return Err(AdmissionError::Estimate {
            path: path.to_path_buf(),
            reason: "series has no frames".into(),
        });
    }
    let mut largest_frame_file = 0u64;
    for frame in &catalog.frames {
        let len = std::fs::metadata(&frame.resolved_path)
            .map_err(|source| SeriesError::Io {
                path: frame.resolved_path.clone(),
                source,
            })?
            .len();
        largest_frame_file = largest_frame_file.max(len);
    }
    let parsing_frame = SourceEstimate {
        points: reference.number_of_points as u64,
        cells: reference.number_of_cells as u64,
        file_bytes: largest_frame_file,
    };
    let field_values: u64 = reference
        .fields
        .iter()
        .map(|f| (f.components as u64).saturating_mul(f.expected_tuples as u64))
        .fold(0u64, u64::saturating_add);
    let retained_per_frame = parsing_frame
        .points
        .saturating_mul(RETAINED_POINT_BYTES)
        .saturating_add(field_values.saturating_mul(RETAINED_FIELD_VALUE_BYTES));
    Ok(Resources {
        memory: parsing_frame
            .decode_memory()
            .saturating_add(retained_per_frame.saturating_mul(catalog.frames.len() as u64)),
        disk: 0,
        shared: parsing_frame.first_picture(),
    })
}

fn env_bytes(name: &str) -> Result<Option<u64>, AdmissionError> {
    match std::env::var(name) {
        Ok(raw) => raw
            .trim()
            .parse::<u64>()
            .map(Some)
            .map_err(|_| AdmissionError::Estimate {
                path: PathBuf::from(name),
                reason: format!("{name} must be a byte count, got '{raw}'"),
            }),
        Err(_) => Ok(None),
    }
}
