use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    num::{NonZeroU32, NonZeroU64},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use isogaze_core::journal::ManifestUpdate;
use isogaze_core::project_lock::{ProjectLock, ProjectLockError};
use isogaze_core::{
    adapter::AdapterFormat,
    admission::ProductBudgets,
    confinement::FilesystemConfinement,
    graph::CancellationToken,
    project::{LoadedProject, PreviewProject, SourceKind},
    project_source::SourceSelection,
    resources::Resources,
};
use isogaze_pipeline::{
    DISK_BYTES, Docker, MEMORY_BYTES, PipelineDocument, ProposalStore, SolveLimits, StageStore,
    draft::Draft,
};
use isogaze_verify::ReportError;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::{
    ErrorCode, PartFinishArgs, PartLookArgs, PartReadArgs, PartStartArgs, ProposalStatusArgs,
    ToolArgs, ToolError,
};

const MAX_PROJECT_BYTES: u64 = 1024 * 1024;
const LOCK_WAIT: Duration = Duration::from_secs(3);
const LOCK_RETRY: Duration = Duration::from_millis(50);
pub(crate) const MAX_ARGUMENT_BYTES: usize = 16 * 1024;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentScope {
    pub readable_roots: Vec<PathBuf>,
    pub writable_roots: Vec<PathBuf>,
    pub allowed_tools: BTreeSet<String>,
    pub budget: ComputeBudget,
    pub approval: ApprovalRules,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ComputeBudget {
    pub memory_bytes: u64,
    pub disk_bytes: u64,
    pub wall_time_ms: u64,
    pub concurrent_processes: usize,
    #[serde(default = "one_core")]
    pub cores: NonZeroU32,
}

fn one_core() -> NonZeroU32 {
    NonZeroU32::MIN
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalRules {
    pub starts_process_requires_approval: bool,
    #[serde(default)]
    pub allow_unconfined_adapters: bool,
}

impl Default for AgentScope {
    fn default() -> Self {
        Self {
            readable_roots: vec![],
            writable_roots: vec![],
            allowed_tools: BTreeSet::new(),
            budget: ComputeBudget {
                memory_bytes: 0,
                disk_bytes: 0,
                wall_time_ms: 1,
                concurrent_processes: 0,
                cores: one_core(),
            },
            approval: ApprovalRules {
                starts_process_requires_approval: true,
                allow_unconfined_adapters: false,
            },
        }
    }
}

#[derive(Deserialize)]
struct ManifestScope {
    #[serde(default)]
    agent_scope: AgentScope,
}

pub(crate) enum AdapterAccess {
    Confined(Vec<PathBuf>),
    UnconfinedApproved,
}

pub(crate) struct ScopedProject {
    path: PathBuf,
    directory: PathBuf,
    project: PreviewProject,
    scope: AgentScope,
}

impl ScopedProject {
    pub(crate) fn open(path: PathBuf) -> Result<Self, ToolError> {
        let directory = path
            .parent()
            .ok_or_else(|| {
                ToolError::new(ErrorCode::InvalidInput, "Project needs a parent directory")
            })?
            .to_path_buf();
        let file = fs::File::open(&path).map_err(ToolError::io)?;
        let mut raw = String::new();
        file.take(MAX_PROJECT_BYTES + 1)
            .read_to_string(&mut raw)
            .map_err(ToolError::io)?;
        if raw.len() as u64 > MAX_PROJECT_BYTES {
            return Err(ToolError::new(
                ErrorCode::BudgetRefused,
                "Project exceeds the manifest byte limit",
            ));
        }
        let project = PreviewProject::from_json(&raw).map_err(ToolError::project)?;
        let ManifestScope {
            agent_scope: mut scope,
        } = serde_json::from_str(&raw).map_err(|error| {
            ToolError::new(ErrorCode::InvalidInput, format!("agent_scope: {error}"))
        })?;
        if scope.budget.wall_time_ms == 0
            || scope.budget.concurrent_processes > tokio::sync::Semaphore::MAX_PERMITS
        {
            return Err(ToolError::new(
                ErrorCode::InvalidInput,
                "agent_scope.budget needs positive wall_time_ms and a supported concurrent_processes limit",
            ));
        }
        for root in scope
            .readable_roots
            .iter_mut()
            .chain(&mut scope.writable_roots)
        {
            *root = fs::canonicalize(directory.join(&*root)).map_err(ToolError::io)?;
            if !root.is_dir() {
                return Err(ToolError::new(
                    ErrorCode::InvalidInput,
                    format!("Scope root {} must be a directory", root.display()),
                ));
            }
        }
        Ok(Self {
            path,
            directory,
            project,
            scope,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn budget(&self) -> Result<ProductBudgets, ToolError> {
        let host = ProductBudgets::detect(&self.directory)
            .map_err(ToolError::admission)?
            .limits();
        Ok(ProductBudgets::with_limits(Resources {
            memory: host.memory.min(self.scope.budget.memory_bytes),
            disk: host.disk.min(self.scope.budget.disk_bytes),
            shared: host.shared.min(self.scope.budget.memory_bytes),
        }))
    }

    pub(crate) fn solve_host(
        &self,
        budget: Resources,
        token: &CancellationToken,
    ) -> Result<Resources, ToolError> {
        let now = self.budget()?.limits();
        let mut host = Resources {
            memory: budget.memory.min(now.memory.max(2 * MEMORY_BYTES)),
            disk: budget.disk.min(now.disk.max(DISK_BYTES)),
            shared: budget.shared,
        };
        if host.memory > 2 * MEMORY_BYTES
            && let Ok(docker) = Docker::local().and_then(|docker| docker.memory_bytes(token))
        {
            host.memory = host.memory.min(docker.saturating_add(MEMORY_BYTES));
        }
        Ok(host)
    }

    pub(crate) fn wall_time(&self) -> Duration {
        Duration::from_millis(self.scope.budget.wall_time_ms)
    }

    pub(crate) fn tool_wall_time(&self, seconds: Option<u64>) -> Result<Duration, ToolError> {
        let Some(seconds) = seconds else {
            return Ok(self.wall_time());
        };
        let requested = isogaze_pipeline::WallTime::from_seconds(seconds)
            .map_err(ToolError::solve)?
            .duration();
        if requested > self.wall_time() {
            return Err(ToolError::new(
                ErrorCode::BudgetRefused,
                format!(
                    "wall_time_s of {seconds} exceeds agent_scope.budget.wall_time_ms of {}",
                    self.scope.budget.wall_time_ms
                ),
            ));
        }
        Ok(requested)
    }

    pub(crate) fn solve_limits(
        &self,
        seconds: Option<u64>,
        limits: Resources,
    ) -> Result<SolveLimits, ToolError> {
        let wall_time = self.tool_wall_time(seconds)?;
        let budget = &self.scope.budget;
        let processes = budget.concurrent_processes as u64;
        if processes == 0 {
            return Err(ToolError::new(
                ErrorCode::BudgetRefused,
                "The agent scope permits no solver process",
            ));
        }
        let share = |total: u64, one_solve: u64| (total / processes).max(total.min(one_solve));
        let memory = share(budget.memory_bytes.min(limits.memory), 2 * MEMORY_BYTES);
        let disk = share(budget.disk_bytes.min(limits.disk), DISK_BYTES);
        let memory_bytes = NonZeroU64::new(memory.saturating_sub(MEMORY_BYTES)).ok_or_else(|| {
            ToolError::new(
                ErrorCode::BudgetRefused,
                "agent_scope.budget.memory_bytes does not leave memory for the solver after the Docker client allowance",
            )
        })?;
        let disk_bytes = NonZeroU64::new(disk).ok_or_else(|| {
            ToolError::new(
                ErrorCode::BudgetRefused,
                "agent_scope.budget.disk_bytes leaves no staging space for the solver",
            )
        })?;
        Ok(SolveLimits {
            wall_time,
            cores: budget.cores,
            memory_bytes,
            disk_bytes,
        })
    }

    pub(crate) fn concurrent_processes(&self) -> usize {
        self.scope.budget.concurrent_processes
    }

    pub(crate) fn allow_tool(&self, name: &str) -> Result<(), ToolError> {
        if self.scope.allowed_tools.contains(name) {
            Ok(())
        } else {
            Err(ToolError::new(
                ErrorCode::PermissionDenied,
                format!("Missing agent_scope.allowed_tools entry {name}"),
            ))
        }
    }

    pub(crate) fn authorize(
        &self,
        args: &mut ToolArgs,
        token: &CancellationToken,
    ) -> Result<Option<AdapterAccess>, ToolError> {
        let (path, format) = match args {
            ToolArgs::Inspect(args) => (&mut args.path, args.format.as_deref()),
            ToolArgs::Validate(args) => (&mut args.path, args.format.as_deref()),
            ToolArgs::Stats(args) => (&mut args.path, None),
            ToolArgs::Slice(args) => (&mut args.path, None),
            ToolArgs::Contour(args) => (&mut args.path, None),
            ToolArgs::Threshold(args) => (&mut args.path, None),
            ToolArgs::Probe(args) => (&mut args.path, None),
            ToolArgs::Surface(args) => (&mut args.path, None),
            ToolArgs::Chain(args) => (&mut args.path, None),
            ToolArgs::History(args) => (&mut args.path, None),
            ToolArgs::Solve(args) => {
                self.allow_process("solver")?;
                args.path = self.source_path(&args.path)?;
                self.mesh_path(&mut args.mesh, token)?;
                args.destination = self.destination(&args.destination)?;
                self.check_root(&self.path, true)?;
                return Ok(None);
            }
            ToolArgs::Mesh(args) => {
                self.allow_process("mesher")?;
                args.path = self.source_path(&args.path)?;
                args.destination = self.destination(&args.destination)?;
                if let Some(export) = &mut args.export {
                    *export = self.destination(export)?;
                    if *export == args.destination {
                        return Err(ToolError::new(
                            ErrorCode::InvalidInput,
                            "destination and export must be different paths",
                        ));
                    }
                }
                return Ok(None);
            }
            ToolArgs::Case(args) => {
                args.path = self.source_path(&args.path)?;
                self.mesh_path(&mut args.mesh, token)?;
                args.destination = self.destination(&args.destination)?;
                return Ok(None);
            }
            ToolArgs::Export(args) => {
                args.destination = self.destination(&args.destination)?;
                let source = self.source()?;
                if AdapterFormat::detect_from_path(&source).is_some() {
                    self.allow_process("VTK adapter")?;
                    if !FilesystemConfinement::available()
                        && !self.scope.approval.allow_unconfined_adapters
                    {
                        return Err(ToolError::new(
                            ErrorCode::PermissionDenied,
                            "Adapter filesystem isolation is unavailable and agent_scope.approval.allow_unconfined_adapters is false",
                        ));
                    }
                }
                return Ok(None);
            }
            ToolArgs::Verify(args) => {
                self.check_root(&self.path, true)?;
                args.path = self.source_path(&args.path)?;
                self.source()?;
                return Ok(None);
            }
            ToolArgs::VerifyReport(_) | ToolArgs::Project(_) => {
                self.source()?;
                return Ok(None);
            }
            ToolArgs::PartEdit(args) => {
                self.allow_process("geometry service and solver")?;
                self.check_draft(&args.draft, true)?;
                return Ok(None);
            }
            ToolArgs::PartLook(PartLookArgs { draft, .. })
            | ToolArgs::PartRead(PartReadArgs { draft }) => {
                self.check_draft(draft, false)?;
                return Ok(None);
            }
            ToolArgs::PartStart(PartStartArgs { draft, .. })
            | ToolArgs::PartFinish(PartFinishArgs { draft, .. }) => {
                self.check_draft(draft, true)?;
                return Ok(None);
            }
            ToolArgs::ProductPropose(_) | ToolArgs::RegionPropose(_) => {
                self.check_root(&self.path, true)?;
                return Ok(None);
            }
            ToolArgs::ContactPropose(_) => {
                self.allow_process("contact search")?;
                self.check_root(&self.path, true)?;
                return Ok(None);
            }
            ToolArgs::ContactDraft(_) => {
                self.allow_process("contact draft")?;
                self.check_root(&self.path, false)?;
                return Ok(None);
            }
            ToolArgs::Fluid(args) => {
                self.allow_process("fluid volume")?;
                self.check_root(&self.path, true)?;
                args.destination = self.destination(&args.destination)?;
                return Ok(None);
            }
            ToolArgs::RegionRead(_) | ToolArgs::ContactRead(_) => {
                self.check_root(&self.path, false)?;
                return Ok(None);
            }
            ToolArgs::ProposalSubmit(_)
            | ToolArgs::ProposalStatus(ProposalStatusArgs { proposal_id: None }) => {
                for input in self
                    .proposals()?
                    .input_paths()
                    .map_err(ToolError::proposal)?
                {
                    self.check_root(&input, false)?;
                }
                return Ok(None);
            }
            ToolArgs::Capabilities(_)
            | ToolArgs::ModelImport(_)
            | ToolArgs::HandCalc(_)
            | ToolArgs::ProductRead(_)
            | ToolArgs::ProposalStatus(_)
            | ToolArgs::Status(_)
            | ToolArgs::Cancel(_) => {
                return Ok(None);
            }
        };
        *path = self.source_path(path)?;
        let Some(adapter) = format
            .and_then(AdapterFormat::parse)
            .or_else(|| AdapterFormat::detect_from_path(path))
        else {
            return Ok(None);
        };
        if self.scope.approval.starts_process_requires_approval {
            return Err(ToolError::new(
                ErrorCode::PermissionDenied,
                "Missing agent_scope.approval for an adapter process",
            ));
        }
        if matches!(
            adapter,
            AdapterFormat::OpenFoam | AdapterFormat::OpenFoamDecomposed
        ) {
            self.check_case(path.parent().expect("canonical source has a parent"), token)?;
        }
        if FilesystemConfinement::available() {
            return Ok(Some(AdapterAccess::Confined(
                self.scope.readable_roots.clone(),
            )));
        }
        if self.scope.approval.allow_unconfined_adapters {
            return Ok(Some(AdapterAccess::UnconfinedApproved));
        }
        Err(ToolError::new(
            ErrorCode::PermissionDenied,
            "Adapter filesystem isolation is unavailable and agent_scope.approval.allow_unconfined_adapters is false",
        ))
    }

    fn allow_process(&self, process: &str) -> Result<(), ToolError> {
        if self.scope.approval.starts_process_requires_approval {
            return Err(ToolError::new(
                ErrorCode::PermissionDenied,
                format!("Missing agent_scope.approval for a {process} process"),
            ));
        }
        Ok(())
    }

    fn mesh_path(
        &self,
        mesh: &mut Option<PathBuf>,
        token: &CancellationToken,
    ) -> Result<(), ToolError> {
        let Some(path) = mesh else {
            return Ok(());
        };
        let requested = self.directory.join(&*path);
        if !requested.is_dir() {
            *path = self.source_path(path)?;
            return Ok(());
        }
        let directory = fs::canonicalize(requested).map_err(ToolError::io)?;
        self.check_case(&directory, token)?;
        for entry in fs::read_dir(&directory).map_err(ToolError::io)? {
            let entry = entry.map_err(ToolError::io)?.path();
            let kind = fs::metadata(&entry).map_err(ToolError::io)?;
            if !kind.is_file() && !kind.is_dir() {
                return Err(ToolError::new(
                    ErrorCode::InvalidInput,
                    format!("Mesh entry {} must be a regular file", entry.display()),
                ));
            }
        }
        *path = directory;
        Ok(())
    }

    fn check_case(&self, case: &Path, token: &CancellationToken) -> Result<(), ToolError> {
        self.check_root(case, false)?;
        let mut visited = BTreeSet::from([case.to_path_buf()]);
        let mut pending = vec![fs::read_dir(case).map_err(ToolError::io)?];
        while let Some(entries) = pending.last_mut() {
            if token.is_cancelled() {
                return Err(ToolError::new(
                    ErrorCode::Cancelled,
                    "OpenFOAM scope check cancelled",
                ));
            }
            let Some(entry) = entries.next() else {
                pending.pop();
                continue;
            };
            let path = entry.map_err(ToolError::io)?.path();
            let resolved = path.canonicalize().map_err(|error| {
                ToolError::new(
                    if error.kind() == io::ErrorKind::PermissionDenied {
                        ErrorCode::PermissionDenied
                    } else {
                        ErrorCode::ToolFailed
                    },
                    format!("Cannot resolve OpenFOAM entry {}: {error}", path.display()),
                )
            })?;
            self.check_root(&resolved, false).map_err(|mut error| {
                error.message = format!("OpenFOAM entry {}: {}", path.display(), error.message);
                error
            })?;
            if fs::metadata(&resolved).map_err(ToolError::io)?.is_dir()
                && visited.insert(resolved.clone())
            {
                pending.push(fs::read_dir(&resolved).map_err(ToolError::io)?);
            }
        }
        Ok(())
    }

    fn source_path(&self, path: &Path) -> Result<PathBuf, ToolError> {
        let path = self.directory.join(path);
        let canonical = match fs::canonicalize(&path) {
            Ok(path) => path,
            Err(error) => {
                if let Some(parent) = path.parent()
                    && let Ok(parent) = fs::canonicalize(parent)
                {
                    self.check_root(&parent, false)?;
                }
                return Err(ToolError::io(error));
            }
        };
        self.check_root(&canonical, false)?;
        if !canonical.is_file() {
            return Err(ToolError::new(
                ErrorCode::InvalidInput,
                "Source must be a regular file",
            ));
        }
        Ok(canonical)
    }

    fn source(&self) -> Result<PathBuf, ToolError> {
        let source = self.source_path(Path::new(&self.project.source_path))?;
        match SourceSelection::from_project(&self.project).map_err(ToolError::project)? {
            Some(SourceSelection::Adapter { .. }) => {
                let format = AdapterFormat::detect_from_path(&source).ok_or_else(|| {
                    ToolError::new(
                        ErrorCode::InvalidInput,
                        "The saved filename does not match its VTK reader",
                    )
                })?;
                self.check_root(&format.source_root(&source).map_err(ToolError::io)?, false)?;
            }
            Some(SourceSelection::Multiblock { .. }) => {
                self.check_root(
                    source.parent().expect("canonical source has a parent"),
                    false,
                )?;
            }
            Some(SourceSelection::Native { .. }) => {
                for piece in isogaze_core::formats::parallel_piece_paths(&source)
                    .map_err(|error| ToolError::new(ErrorCode::InvalidInput, error.to_string()))?
                {
                    self.check_root(&piece, false)?;
                }
            }
            None => {}
        }
        Ok(source)
    }

    pub(crate) fn read_solver_report(
        &self,
    ) -> Result<isogaze_verify::VerificationReport, isogaze_verify::ReportError> {
        isogaze_verify::VerificationReport::read_solver_project(&self.project)
    }

    pub(crate) fn store_solver_report(
        &self,
        report: &isogaze_verify::VerificationReport,
        token: &CancellationToken,
    ) -> Result<(), ToolError> {
        let lock = self
            .wait_for_lock(token)
            .map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()))?;
        self.update(
            &lock,
            "solve_run",
            |error| ToolError::new(ErrorCode::ToolFailed, error.to_string()),
            |latest| Ok(report.store_solver_project(latest.project, &latest.path)),
        )
    }

    pub(crate) fn store_verification_report(
        &self,
        lock: &ProjectLock,
        report: &isogaze_verify::VerificationReport,
    ) -> Result<(), ToolError> {
        self.update(
            lock,
            "verify_run",
            crate::verification::report_error,
            |latest| Ok(report.store_project(latest.verification_project()?)),
        )
    }

    pub(crate) fn wait_for_lock(
        &self,
        token: &CancellationToken,
    ) -> Result<ProjectLock, ProjectLockError> {
        let deadline = Instant::now() + LOCK_WAIT;
        loop {
            match ProjectLock::try_acquire(&self.path) {
                Err(ProjectLockError::Locked { .. })
                    if Instant::now() < deadline && !token.is_cancelled() =>
                {
                    std::thread::sleep(LOCK_RETRY);
                }
                outcome => return outcome,
            }
        }
    }

    fn update(
        &self,
        lock: &ProjectLock,
        tool: &str,
        refused: impl FnOnce(ReportError) -> ToolError,
        store: impl FnOnce(Self) -> Result<Result<(), ReportError>, ToolError>,
    ) -> Result<(), ToolError> {
        let failed = |error: String| ToolError::new(ErrorCode::ToolFailed, error);
        let update = ManifestUpdate::begin(lock).map_err(|error| failed(error.to_string()))?;
        let latest = Self::open(self.path.clone())?;
        latest.allow_tool(tool)?;
        latest.check_root(&latest.path, true)?;
        let unsynced = match store(latest)? {
            Err(error) if !error.is_stored() => return Err(refused(error)),
            stored => stored.map_err(|error| error.to_string()),
        };
        let journaled = update
            .commit()
            .map(|_| ())
            .map_err(|error| error.to_string());
        unsynced
            .and(journaled)
            .map_err(|error| failed(format!("The report was stored. {error}")))
    }

    pub(crate) fn verification_project(&self) -> Result<LoadedProject, ToolError> {
        if self.project.source_kind != SourceKind::Vtu {
            return Err(ToolError::new(
                ErrorCode::Unsupported,
                "Project verification supports an exact VTU solver result source",
            ));
        }
        self.loaded()
    }

    pub(crate) fn loaded(&self) -> Result<LoadedProject, ToolError> {
        let resolved_source_path = self.source()?;
        let observed_source_sha256 = self
            .project
            .fingerprint_at(&resolved_source_path)
            .map_err(ToolError::project)?;
        let source_fingerprint_matches = observed_source_sha256 == self.project.source_sha256;
        Ok(LoadedProject {
            project_path: self.path.clone(),
            resolved_source_path,
            observed_source_sha256,
            source_fingerprint_matches,
            project: self.project.clone(),
        })
    }

    fn check_record_destination(&self, dest: &Path) -> Result<(), ToolError> {
        if is_within(dest, &StageStore::path_for(&self.path)) {
            return Err(ToolError::new(
                ErrorCode::PermissionDenied,
                "The project's stage store accepts results only from `isogaze run`",
            ));
        }
        if is_within(dest, &ProposalStore::path_for(&self.path)) {
            return Err(ToolError::new(
                ErrorCode::PermissionDenied,
                "The project's proposal store accepts entries only from proposal_submit",
            ));
        }
        if folded(dest).starts_with(&format!("{}.", folded(&self.path))) {
            return Err(ToolError::new(
                ErrorCode::PermissionDenied,
                "Names that extend the project file name are reserved for its own records",
            ));
        }
        Ok(())
    }

    fn destination(&self, path: &Path) -> Result<PathBuf, ToolError> {
        let path = self.directory.join(path);
        let name = path.file_name().ok_or_else(|| {
            ToolError::new(
                ErrorCode::InvalidInput,
                "Export needs a destination filename",
            )
        })?;
        self.check_record_destination(&path)?;
        let parent = fs::canonicalize(path.parent().expect("absolute export path has a parent"))
            .map_err(ToolError::io)?;
        self.check_root(&parent, true)?;
        let dest = parent.join(name);
        self.check_record_destination(&dest)?;
        for input in self.design_inputs()? {
            if names_a_version(&dest, &input) {
                return Err(ToolError::new(
                    ErrorCode::PermissionDenied,
                    "Names that extend a design input are reserved for the versions that an approval keeps",
                ));
            }
            if is_within(&dest, &input) || is_within(&input, &dest) {
                return Err(ToolError::new(
                    ErrorCode::PermissionDenied,
                    "A design input of the project changes only through an approved proposal",
                ));
            }
        }
        match fs::symlink_metadata(&dest) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let target = fs::canonicalize(&dest).map_err(|_| ToolError::new(
                        ErrorCode::PermissionDenied,
                        "Missing agent_scope.writable_roots entry for unresolved destination symlink",
                    ))?;
                    self.check_root(&target, true)?;
                }
                Err(ToolError::new(
                    ErrorCode::PermissionDenied,
                    "Missing agent_scope.approval for replacing an existing destination",
                ))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(dest),
            Err(error) => Err(ToolError::io(error)),
        }
    }

    pub(crate) fn proposals(&self) -> Result<ProposalStore, ToolError> {
        ProposalStore::new(&self.path).map_err(ToolError::proposal)
    }

    fn design_inputs(&self) -> Result<Vec<PathBuf>, ToolError> {
        let Some(pipeline) =
            PipelineDocument::of_project(&self.project).map_err(ToolError::solve)?
        else {
            return Ok(Vec::new());
        };
        let mesh = located(self.directory.join(pipeline.mesh));
        let mut inputs = vec![located(self.directory.join(pipeline.case))];
        if let Some(geometry) = isogaze_pipeline::requested_geometry(&mesh) {
            inputs.push(located(geometry));
        }
        inputs.push(mesh);
        Ok(inputs)
    }

    fn check_draft(&self, draft: &str, write: bool) -> Result<(), ToolError> {
        let directory = Draft::directory(&self.path, draft).map_err(ToolError::solve)?;
        self.check_root(&self.path, write)?;
        self.check_root(&directory, write)
    }

    fn check_root(&self, path: &Path, write: bool) -> Result<(), ToolError> {
        let (entry, roots) = if write {
            ("writable_roots", &self.scope.writable_roots)
        } else {
            ("readable_roots", &self.scope.readable_roots)
        };
        if roots.iter().any(|root| path.starts_with(root)) {
            return Ok(());
        }
        Err(ToolError::new(
            ErrorCode::PermissionDenied,
            format!("Missing agent_scope.{entry} entry for {}", path.display()),
        ))
    }
}

fn located(path: PathBuf) -> PathBuf {
    if let Ok(resolved) = path.canonicalize() {
        return resolved;
    }
    match (path.parent().map(Path::canonicalize), path.file_name()) {
        (Some(Ok(parent)), Some(name)) => parent.join(name),
        _ => path,
    }
}

fn folded(path: &Path) -> String {
    path.to_string_lossy()
        .nfd()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .nfd()
        .collect()
}

fn names_a_version(path: &Path, input: &Path) -> bool {
    let (Some(directory), Some(name)) = (input.parent(), input.file_name()) else {
        return false;
    };
    let name = name.to_string_lossy();
    let path = folded(path);
    [format!("{name}.p-"), format!(".{name}.")]
        .iter()
        .any(|reserved| path.starts_with(&folded(&directory.join(reserved))))
}

fn is_within(path: &Path, directory: &Path) -> bool {
    Path::new(&folded(path)).starts_with(folded(directory))
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::workflow::{default_project_for_source, open_source};

    const GIB: u64 = 1 << 30;

    fn project(memory_bytes: u64, disk_bytes: u64) -> (tempfile::TempDir, ScopedProject) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("project.json");
        let source = directory.path().join("f-cube.vtu");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            &source,
        )
        .unwrap();
        let project = default_project_for_source(&open_source(&source).unwrap(), &path).unwrap();
        let mut scope = AgentScope::default();
        scope.budget.memory_bytes = memory_bytes;
        scope.budget.disk_bytes = disk_bytes;
        scope.budget.concurrent_processes = 2;
        let project = ScopedProject {
            path,
            directory: directory.path().to_owned(),
            project,
            scope,
        };
        (directory, project)
    }

    fn resources(memory: u64, disk: u64) -> Resources {
        Resources {
            memory,
            disk,
            shared: 0,
        }
    }

    #[test]
    fn the_documented_scope_runs_one_solve_at_a_time() {
        let document = include_str!("../../../docs/agent/interface.md");
        let documented = |key: &str| -> u64 {
            let (_, value) = document.split_once(&format!("\"{key}\": ")).unwrap();
            value
                .split([',', '\r', '\n'])
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        let (memory, disk) = (documented("memory_bytes"), documented("disk_bytes"));
        assert_eq!(documented("concurrent_processes"), 2);
        let (_directory, project) = project(memory, disk);
        let limits = project
            .solve_limits(None, resources(16 * GIB, 8 * GIB))
            .unwrap();
        assert_eq!(limits.memory_bytes.get(), MEMORY_BYTES);
        assert_eq!(limits.disk_bytes.get(), disk);
        let budget = ProductBudgets::with_limits(resources(memory, disk));
        let first = budget.reserve(limits.resources(1), "first").unwrap();
        assert!(budget.reserve(limits.resources(1), "second").is_err());
        drop(first);
        budget.reserve(limits.resources(1), "second").unwrap();
    }

    #[test]
    fn two_solves_share_the_smaller_of_scope_and_host() {
        for (scope, host, shared) in [
            (
                resources(8 * GIB, 2 * GIB),
                resources(16 * GIB, 8 * GIB),
                resources(8 * GIB, 2 * GIB),
            ),
            (
                resources(64 * GIB, 64 * GIB),
                resources(4 * GIB, GIB),
                resources(4 * GIB, GIB),
            ),
        ] {
            let (_directory, project) = project(scope.memory, scope.disk);
            let limits = project.solve_limits(None, host).unwrap();
            assert_eq!(limits.memory_bytes.get(), shared.memory / 2 - MEMORY_BYTES);
            assert_eq!(limits.disk_bytes.get(), shared.disk / 2);
            let budget = ProductBudgets::with_limits(shared);
            let _first = budget.reserve(limits.resources(1), "first").unwrap();
            let _second = budget.reserve(limits.resources(1), "second").unwrap();
        }
    }
}
