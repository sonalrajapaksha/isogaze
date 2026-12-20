//! Product-level admission: one budget ledger over decode memory, adapter staging disk and
//! renderer/shared memory, consulted before a source is decoded.
//!
//! The ledger is cooperative accounting of declared estimates. Only external adapter workers
//! are additionally enforced (see `footprint`). Refusal happens before any decode, holds no
//! lease, and therefore cannot disturb a source that is already open.
use crate::{
    Dataset,
    catalog::catalog_vtu_ascii,
    graph::CancellationToken,
    resources::{Budget, Lease, MemoryPolicy, ResourceError, Resources, host_memory_snapshot},
    vtk_series::{SeriesError, catalog_vtu_series},
    vtk_xml::VtkXmlError,
};
use std::{
    fmt,
    path::{Path, PathBuf},
};
use thiserror::Error;

pub const ENV_MEMORY_BUDGET: &str = "ISOGAZE_MEMORY_BUDGET_BYTES";
pub const ENV_STAGING_BUDGET: &str = "ISOGAZE_STAGING_BUDGET_BYTES";
pub const ENV_SHARED_BUDGET: &str = "ISOGAZE_SHARED_BUDGET_BYTES";

/// Master-spec default: decode and staging work may use at most 60% of host memory.
const MEMORY_PERCENT: u64 = 60;
/// Master-spec default: renderer or shared-memory work may use at most 70% of the device pool.
const SHARED_PERCENT: u64 = 70;
/// Staging may use at most half of the free space on the staging volume.
const STAGING_PERCENT: u64 = 50;
/// Used when the host cannot report its memory (non-macOS/Linux) and no override is given.
const FALLBACK_HOST_MEMORY: u64 = 4 * 1024 * 1024 * 1024;
const FIXED_DECODE_OVERHEAD: u64 = 16 * 1024 * 1024;
/// CPU rasterizer framebuffer, depth and pick buffers at the largest supported window.
const FRAMEBUFFER_ALLOWANCE: u64 = 32 * 1024 * 1024;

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
    /// The request alone exceeds the limit, or the limit is currently held by open sources.
    #[error(
        "refused: {what} needs {requested} bytes of {dimension} but the limit is {limit} bytes ({held} held by open sources); the current source was left unchanged"
    )]
    Refused {
        what: String,
        dimension: Dimension,
        requested: u64,
        limit: u64,
        held: u64,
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

/// Counts that size a decode. `file_bytes` bounds field payloads.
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

    /// Conservative peak decode memory: 128 B per point, 256 B per cell, the text size for field
    /// payloads and a fixed parser overhead. Calibrated against measured peak footprint of the
    /// release CLI decoding generated hexahedral ASCII grids (see
    /// `docs/data/phase-04-evidence/footprint`), where it stayed at least 1.25x above the
    /// measurement. Other cell types or field layouts are not calibrated.
    pub fn decode_memory(self) -> u64 {
        self.points
            .saturating_mul(128)
            .saturating_add(self.cells.saturating_mul(256))
            .saturating_add(self.file_bytes)
            .saturating_add(FIXED_DECODE_OVERHEAD)
    }

    /// Render snapshot geometry (triangles, edges, points) plus the framebuffer allowance.
    pub fn render_shared(self) -> u64 {
        self.points
            .saturating_mul(64)
            .saturating_add(self.cells.saturating_mul(256))
            .saturating_add(FRAMEBUFFER_ALLOWANCE)
    }
}

/// Holds leases for an open source. Dropping it releases every reservation at once.
#[derive(Debug)]
pub struct SourceAdmission {
    pub reserved: Resources,
    _leases: Vec<Lease>,
}

impl SourceAdmission {
    /// Adds a further reservation (for example renderer memory once the decoded size is known).
    /// On refusal nothing is added and existing reservations stay held.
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
        self._leases.push(lease);
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ProductBudgets {
    budget: Budget,
    host_memory: Option<u64>,
}

impl ProductBudgets {
    pub fn with_limits(limits: Resources) -> Self {
        Self {
            budget: Budget::new(limits),
            host_memory: None,
        }
    }

    /// Derives limits from the host's *available* memory (`MemoryPolicy`: 60% of available
    /// minus a safety reserve), the shared/device pool and staging free space. On macOS the
    /// shared pool is 70% of Metal's `recommendedMaxWorkingSetSize` less what the device
    /// already holds, capped by the host limit on unified memory. Environment overrides
    /// (`ISOGAZE_MEMORY_BUDGET_BYTES`, `ISOGAZE_STAGING_BUDGET_BYTES`,
    /// `ISOGAZE_SHARED_BUDGET_BYTES`) win, and a malformed value is an error, never ignored.
    pub fn detect(staging_root: &Path) -> Result<Self, AdmissionError> {
        let snapshot = host_memory_snapshot().ok();
        let policy = MemoryPolicy::default();
        let computed = snapshot.map(|host| policy.compute_budgets(&host, None));
        let fallback_memory = FALLBACK_HOST_MEMORY / 100 * MEMORY_PERCENT;
        let fallback_shared = FALLBACK_HOST_MEMORY / 100 * SHARED_PERCENT;
        let host_cap = computed.map_or(fallback_memory, |c| c.host_budget_bytes);
        let shared_default = match crate::gpu::gpu_info() {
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
        let memory = env_bytes(ENV_MEMORY_BUDGET)?.unwrap_or(host_cap);
        let shared = env_bytes(ENV_SHARED_BUDGET)?.unwrap_or(shared_default);
        let staging = match env_bytes(ENV_STAGING_BUDGET)? {
            Some(v) => v,
            None => crate::resources::available_disk_bytes(staging_root)
                .map_or(0, |free| free / 100 * STAGING_PERCENT),
        };
        Ok(Self {
            budget: Budget::new(Resources {
                memory,
                disk: staging,
                shared,
            }),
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

    /// Installed physical memory, when the platform reports it.
    pub fn host_memory(&self) -> Option<u64> {
        self.host_memory
    }

    pub fn reserve(&self, amount: Resources, what: &str) -> Result<Lease, AdmissionError> {
        let limit = self.budget.limit();
        let held = self.budget.used();
        self.budget.try_reserve(amount).map_err(|error| {
            let (dimension, requested, limit, held) = if amount.memory > limit.memory - held.memory
            {
                (Dimension::Memory, amount.memory, limit.memory, held.memory)
            } else if amount.disk > limit.disk - held.disk {
                (Dimension::Staging, amount.disk, limit.disk, held.disk)
            } else {
                (Dimension::Shared, amount.shared, limit.shared, held.shared)
            };
            match error {
                ResourceError::Cancelled => AdmissionError::Cancelled,
                _ => AdmissionError::Refused {
                    what: what.to_string(),
                    dimension,
                    requested,
                    limit,
                    held,
                },
            }
        })
    }

    /// Reserve an explicit resource triple for a streaming job.
    pub fn admit_resources(
        &self,
        request: Resources,
        what: &str,
    ) -> Result<SourceAdmission, AdmissionError> {
        let lease = self.reserve(request, what)?;
        Ok(SourceAdmission {
            reserved: request,
            _leases: vec![lease],
        })
    }

    /// Admit decoding a catalogued source before any payload is read.
    pub fn admit_estimate(
        &self,
        estimate: SourceEstimate,
        copies: u64,
        what: &str,
    ) -> Result<SourceAdmission, AdmissionError> {
        let request = Resources {
            memory: estimate.decode_memory().saturating_mul(copies),
            disk: 0,
            shared: estimate.render_shared(),
        };
        let lease = self.reserve(request, what)?;
        Ok(SourceAdmission {
            reserved: request,
            _leases: vec![lease],
        })
    }

    /// Admit an ASCII VTU after a streaming catalog pass, which holds no payload in memory.
    pub fn admit_vtu(&self, path: &Path) -> Result<SourceAdmission, AdmissionError> {
        let estimate = vtu_estimate(path)?;
        self.admit_estimate(estimate, 1, &path.display().to_string())
    }

    /// Admit decoding every frame of a PVD series (full-series consumers such as `history`).
    pub fn admit_pvd_series(&self, path: &Path) -> Result<SourceAdmission, AdmissionError> {
        let catalog = catalog_vtu_series(path)?;
        let estimate = pvd_frame_estimate(path, &catalog)?;
        self.admit_estimate(
            estimate,
            catalog.frames.len() as u64,
            &path.display().to_string(),
        )
    }

    /// Admit decoding one PVD frame (selective readers).
    pub fn admit_pvd_frame(&self, path: &Path) -> Result<SourceAdmission, AdmissionError> {
        let catalog = catalog_vtu_series(path)?;
        let estimate = pvd_frame_estimate(path, &catalog)?;
        self.admit_estimate(estimate, 1, &path.display().to_string())
    }

    /// Admit an already decoded dataset's render snapshot (adapter and multiblock outputs,
    /// whose counts are unknown until decoded). Refusal drops the dataset's owner's work only.
    pub fn admit_render(
        &self,
        dataset: &Dataset,
        what: &str,
    ) -> Result<SourceAdmission, AdmissionError> {
        let request = Resources {
            shared: SourceEstimate::from_dataset(dataset).render_shared(),
            ..Resources::default()
        };
        let lease = self.reserve(request, what)?;
        Ok(SourceAdmission {
            reserved: request,
            _leases: vec![lease],
        })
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
