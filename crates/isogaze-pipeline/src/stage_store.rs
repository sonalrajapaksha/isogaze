use crate::{
    DISK_BYTES, SolveError,
    docker::{is_directory, is_file, is_managed_staging_dir_name},
};
use isogaze_core::{
    graph::{
        CostClass, GraphRevision, NodeId, OutputPort, PipelineStage, PortType, Stage, StageInput,
        StageOperation,
    },
    project::{sha256_bytes, sha256_file},
    sidecar::{open_regular, read_regular, replace_regular, require_regular_or_missing},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const RECORD_VERSION: u32 = 1;
const LOCK_PATIENCE: Duration = Duration::from_secs(1);
const LOCK_RETRY: Duration = Duration::from_millis(20);
pub(crate) const RECORD_FILE: &str = "record.json";
const INPUTS_VERSION: u32 = 1;
const INPUTS_FILE: &str = "inputs.json";
const RECORD_BYTES: u64 = 64 * 1024;
const LOCK_FILE: &str = "lock";
const STAGED_PREFIX: &str = "staged-";
const TEMPORARY_PREFIXES: [&str; 3] = [".record.json.", ".inputs.json.", ".active-staging.json."];
const ACTIVE_STAGING_FILE: &str = "active-staging.json";
pub(crate) const RUN_DIR_PREFIX: &str = "isogaze-run-";
pub(crate) const RUN_OWNER_FILE: &str = ".isogaze-run-owner";
pub(crate) const RUN_OWNER_MARKER: &str = "isogaze-run-staging-v1";

#[derive(Debug, Deserialize, Serialize)]
struct ActiveRun {
    run_dir: String,
    #[serde(default)]
    temporary_directory: Option<PathBuf>,
}

impl ActiveRun {
    fn ran_under(&self, base_root: &Path) -> bool {
        self.temporary_directory.as_ref().is_some_and(|recorded| {
            recorded
                .canonicalize()
                .is_ok_and(|recorded| base_root.canonicalize().is_ok_and(|root| root == recorded))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageName {
    Geometry,
    Mesh,
    Case,
    Solve,
    Verify,
}

impl StageName {
    pub const ALL: [Self; 5] = [
        Self::Geometry,
        Self::Mesh,
        Self::Case,
        Self::Solve,
        Self::Verify,
    ];

    pub(crate) fn directory(self) -> &'static str {
        match self {
            Self::Geometry => "geometry",
            Self::Mesh => "mesh",
            Self::Case => "case",
            Self::Solve => "solve",
            Self::Verify => "verify",
        }
    }

    pub fn directory_name(self) -> &'static str {
        self.directory()
    }

    pub const fn revision(self) -> u32 {
        match self {
            Self::Geometry => 1,
            Self::Mesh => 3,
            Self::Case => 6,
            Self::Solve => 4,
            Self::Verify => 11,
        }
    }

    const fn id(self) -> NodeId {
        NodeId(self as u64 + 1)
    }

    const fn output(self) -> PortType {
        match self {
            Self::Geometry => PortType::Geometry,
            Self::Mesh => PortType::Mesh,
            Self::Case => PortType::Case,
            Self::Solve => PortType::Solution,
            Self::Verify => PortType::Report,
        }
    }

    const fn upstream(self) -> &'static [Self] {
        match self {
            Self::Geometry => &[],
            Self::Mesh => &[Self::Geometry],
            Self::Case => &[Self::Mesh],
            Self::Solve => &[Self::Case],
            Self::Verify => &[Self::Case, Self::Solve],
        }
    }

    pub(crate) fn declare(self, signature: &StageSignature) -> Stage {
        let stage = PipelineStage {
            outputs: vec![self.output()],
            cost: match self {
                Self::Geometry => CostClass::Input,
                Self::Mesh | Self::Solve => CostClass::External,
                Self::Case | Self::Verify => CostClass::Compute,
            },
            content_signature: signature.content(),
        };
        Stage {
            id: self.id(),
            operation: match self {
                Self::Geometry => StageOperation::Geometry(stage),
                Self::Mesh => StageOperation::Mesh(stage),
                Self::Case => StageOperation::Case(stage),
                Self::Solve => StageOperation::Solve(stage),
                Self::Verify => StageOperation::Verify(stage),
            },
            inputs: self
                .upstream()
                .iter()
                .map(|upstream| StageInput {
                    source: OutputPort {
                        stage: upstream.id(),
                        port: 0,
                    },
                    port_type: upstream.output(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct StageSignature(String);

impl StageSignature {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn new(stage: StageName, completed: &[StageRecord], inputs: &[&[u8]]) -> Self {
        Self::at_revision(stage, stage.revision(), completed, inputs)
    }

    fn at_revision(
        stage: StageName,
        revision: u32,
        completed: &[StageRecord],
        inputs: &[&[u8]],
    ) -> Self {
        let mut content = Vec::new();
        let mut add = |bytes: &[u8]| {
            content.extend((bytes.len() as u64).to_le_bytes());
            content.extend(bytes);
        };
        add(stage.directory().as_bytes());
        add(env!("CARGO_PKG_VERSION").as_bytes());
        add(&revision.to_le_bytes());
        for upstream in completed
            .iter()
            .filter(|record| stage.upstream().contains(&record.stage))
        {
            add(upstream.signature.0.as_bytes());
        }
        for input in inputs {
            add(input);
        }
        Self(sha256_bytes(&content))
    }

    pub(crate) fn content(&self) -> u64 {
        self.0
            .get(..16)
            .and_then(|digits| u64::from_str_radix(digits, 16).ok())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StageRecord {
    pub stage: StageName,
    pub signature: StageSignature,
    pub artifact_sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreRecord {
    version: u32,
    stages: Vec<StageRecord>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredInputs {
    version: u32,
    record_sha256: String,
    pub mesh_request_sha256: String,
    pub case_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trial_size_bits: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refined_at: Option<crate::RefinedPlace>,
}

fn lock_within(lock: &File, patience: Duration) -> Result<(), TryLockError> {
    let started = Instant::now();
    loop {
        match lock.try_lock() {
            Err(TryLockError::WouldBlock) if started.elapsed() < patience => {
                std::thread::sleep(LOCK_RETRY);
            }
            result => return result,
        }
    }
}

#[derive(Debug)]
pub struct StageStore {
    root: PathBuf,
    trial: Option<tempfile::TempDir>,
    _lock: File,
}

impl StageStore {
    pub fn path_for(project: &Path) -> PathBuf {
        let mut path = project.as_os_str().to_owned();
        path.push(".stages");
        path.into()
    }

    pub fn open(root: &Path) -> Result<Self, SolveError> {
        match fs::symlink_metadata(root) {
            Ok(metadata) if !metadata.is_dir() => return Err(not_a_store(root)),
            Ok(_) => {
                if !root.join(RECORD_FILE).is_file() && !holds_only_an_interrupted_open(root)? {
                    return Err(not_a_store(root));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir(root)?,
            Err(error) => return Err(error.into()),
        }
        for name in [RECORD_FILE, INPUTS_FILE, ACTIVE_STAGING_FILE] {
            require_regular_or_missing(&root.join(name))?;
        }
        let lock = open_regular(
            OpenOptions::new().create(true).truncate(false).write(true),
            &root.join(LOCK_FILE),
        )?;
        lock_within(&lock, LOCK_PATIENCE).map_err(|error| match error {
            TryLockError::WouldBlock => SolveError::Failed(format!(
                "another run is using the stage store {}",
                root.display()
            )),
            TryLockError::Error(error) => error.into(),
        })?;
        let store = Self {
            root: root.canonicalize()?,
            trial: None,
            _lock: lock,
        };
        if !store.root.join(RECORD_FILE).is_file() {
            store.save(&[])?;
        }
        store.remove_abandoned_staging()?;
        Ok(store)
    }

    pub(crate) fn directory(&self, stage: StageName) -> PathBuf {
        self.work_root().join(stage.directory())
    }

    fn work_root(&self) -> &Path {
        self.trial
            .as_ref()
            .map_or(&self.root, tempfile::TempDir::path)
    }

    pub(crate) fn refinement(&self) -> Result<Self, SolveError> {
        let scratch = Self {
            root: self.root.clone(),
            trial: Some(self.staging()?),
            _lock: self._lock.try_clone()?,
        };
        scratch.save(&[])?;
        Ok(scratch)
    }

    pub(crate) fn accept_refinement(&self, trial: &Self) -> Result<(), SolveError> {
        let records = stored_stages(trial.work_root())?;
        if records.iter().map(|record| record.stage).ne(StageName::ALL) {
            return Err(SolveError::InvalidMesh(
                "The refinement is missing a completed stage".into(),
            ));
        }
        let inputs = stored_inputs(trial.work_root())
            .ok_or_else(|| SolveError::InvalidMesh("Missing refinement inputs".into()))?;
        self.save(&[])?;
        for record in &records {
            self.install_directory(record.stage, &trial.directory(record.stage))?;
        }
        self.save(&records)?;
        self.save_inputs(
            inputs.mesh_request_sha256,
            inputs.case_sha256,
            inputs.trial_size_bits.map(f64::from_bits),
            inputs.refined_at,
        )
    }

    pub(crate) fn set_active_run_dir(&self, run_dir: &Path) -> Result<(), SolveError> {
        let run_dir = run_dir.canonicalize()?;
        let name = run_dir
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| is_valid_run_dir_name(name))
            .ok_or_else(|| {
                SolveError::Failed(format!(
                    "invalid run staging directory: {}",
                    run_dir.display()
                ))
            })?;
        let payload = serde_json::json!({
            "run_dir": name,
            "temporary_directory": run_dir.parent(),
        });
        Ok(replace_regular(
            &self.root.join(ACTIVE_STAGING_FILE),
            payload.to_string().as_bytes(),
        )?)
    }

    pub(crate) fn release_run_dir(&self, run_path: &Path) -> Result<(), SolveError> {
        remove_run_dir(run_path)?;
        self.forget_run_dir()
    }

    fn forget_run_dir(&self) -> Result<(), SolveError> {
        match fs::remove_file(self.root.join(ACTIVE_STAGING_FILE)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    pub fn has_abandoned_containers(&self) -> bool {
        self.root
            .join(ACTIVE_STAGING_FILE)
            .symlink_metadata()
            .is_ok()
    }

    pub fn recover_containers(
        &self,
        docker: &crate::Docker,
    ) -> Result<Vec<crate::docker::RecoveredStaging>, SolveError> {
        self.recover_containers_under(docker, &std::env::temp_dir())
    }

    pub(crate) fn recover_local_containers(
        &self,
    ) -> Result<Vec<crate::docker::RecoveredStaging>, SolveError> {
        self.recover_containers_with(&std::env::temp_dir(), |path| {
            crate::Docker::local()?.recover_staging(path)
        })
    }

    pub(crate) fn recover_containers_under(
        &self,
        docker: &crate::Docker,
        base_root: &Path,
    ) -> Result<Vec<crate::docker::RecoveredStaging>, SolveError> {
        self.recover_containers_with(base_root, |path| docker.recover_staging(path))
    }

    fn recover_containers_with(
        &self,
        base_root: &Path,
        recover: impl FnOnce(&Path) -> Result<crate::docker::StagingRecovery, SolveError>,
    ) -> Result<Vec<crate::docker::RecoveredStaging>, SolveError> {
        let active_file = self.root.join(ACTIVE_STAGING_FILE);
        if !self.has_abandoned_containers() {
            return Ok(Vec::new());
        }
        let Some(active) = read_active_run(&active_file) else {
            return Err(SolveError::Failed(format!(
                "{} does not name a run directory of Isogaze. Remove any container that `docker ps --all --filter name=isogaze-` lists and no other run uses, delete this file, then try again",
                active_file.display()
            )));
        };
        let run_path = base_root.join(&active.run_dir);
        let same_root = active.ran_under(base_root);
        if active.temporary_directory.is_some() && !same_root {
            return Err(SolveError::Failed(ran_elsewhere(
                &active,
                base_root,
                &active_file,
            )));
        }
        match fs::symlink_metadata(&run_path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound && !same_root => {
                return Err(SolveError::Failed(ran_elsewhere(
                    &active,
                    base_root,
                    &active_file,
                )));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.forget_run_dir()?;
                return Ok(Vec::new());
            }
            Err(error) => return Err(error.into()),
            Ok(metadata) if !metadata.is_dir() => {
                return Err(SolveError::Failed(format!(
                    "{} is not a directory, so its containers cannot be recovered. Check it, delete {}, then try again",
                    run_path.display(),
                    active_file.display()
                )));
            }
            Ok(_) => {}
        }
        if !owns_run_dir(&run_path)? {
            return Err(SolveError::Failed(format!(
                "{} has no ownership marker of Isogaze. Check its content, delete {}, then try again",
                run_path.display(),
                active_file.display()
            )));
        }
        let recovery = recover(&run_path)?;
        if let Some(path) = recovery.in_use.first() {
            return Err(SolveError::Failed(format!(
                "another process still uses {}. Wait for it or stop it, then try again",
                path.display()
            )));
        }
        self.release_run_dir(&run_path)?;
        Ok(recovery.recovered)
    }

    pub fn invalidate_from(&self, stage: StageName) -> Result<Vec<StageName>, SolveError> {
        let cutoff = StageName::ALL
            .iter()
            .position(|&s| s == stage)
            .unwrap_or(StageName::ALL.len());
        let intact = self.intact();
        let kept: Vec<StageRecord> = intact
            .into_iter()
            .filter(|record| {
                StageName::ALL
                    .iter()
                    .position(|&s| s == record.stage)
                    .is_some_and(|idx| idx < cutoff)
            })
            .collect();
        let mut invalidated = Vec::new();
        for &target in &StageName::ALL[cutoff..] {
            let dir = self.directory(target);
            match fs::symlink_metadata(&dir) {
                Ok(meta) if meta.is_dir() => {
                    fs::remove_dir_all(&dir)?;
                    invalidated.push(target);
                }
                Ok(_) => {
                    fs::remove_file(&dir)?;
                    invalidated.push(target);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.save(&kept)?;
        Ok(invalidated)
    }

    pub fn inspect_intact(root: &Path) -> Vec<StageName> {
        stored_stages(root)
            .unwrap_or_default()
            .into_iter()
            .zip(StageName::ALL)
            .take_while(|(record, stage)| {
                record.stage == *stage
                    && tree_sha256(&root.join(stage.directory()))
                        .is_ok_and(|digest| digest == record.artifact_sha256)
            })
            .map(|(record, _)| record.stage)
            .collect()
    }

    pub fn inspect_abandoned_containers(root: &Path) -> Vec<String> {
        let Some(active) = read_active_run(&root.join(ACTIVE_STAGING_FILE)) else {
            return Vec::new();
        };
        let staging_root = std::env::temp_dir().join(active.run_dir);
        let Ok(meta) = fs::symlink_metadata(&staging_root) else {
            return Vec::new();
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(&staging_root) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                is_managed_staging_dir_name(&name).then_some(name)
            })
            .collect();
        names.sort_unstable();
        names
    }

    pub fn describe_active_run(root: &Path) -> Option<String> {
        let path = root.join(ACTIVE_STAGING_FILE);
        path.symlink_metadata().ok()?;
        Some(match read_active_run(&path) {
            Some(ActiveRun {
                run_dir,
                temporary_directory: Some(directory),
            }) => format!(
                "a run that is active or was interrupted uses {run_dir} in {}",
                directory.display()
            ),
            Some(active) => format!(
                "a run that is active or was interrupted uses {}",
                active.run_dir
            ),
            None => format!("{} is unreadable", path.display()),
        })
    }

    pub(crate) fn intact(&self) -> Vec<StageRecord> {
        stored_stages(self.work_root())
            .unwrap_or_default()
            .into_iter()
            .zip(StageName::ALL)
            .take_while(|(record, stage)| {
                record.stage == *stage
                    && tree_sha256(&self.directory(*stage))
                        .is_ok_and(|digest| digest == record.artifact_sha256)
            })
            .map(|(record, _)| record)
            .collect()
    }

    pub(crate) fn save(&self, stages: &[StageRecord]) -> Result<(), SolveError> {
        let record = StoreRecord {
            version: RECORD_VERSION,
            stages: stages.to_vec(),
        };
        let bytes =
            serde_json::to_vec(&record).map_err(|error| SolveError::Failed(error.to_string()))?;
        Ok(replace_regular(
            &self.work_root().join(RECORD_FILE),
            &bytes,
        )?)
    }

    pub(crate) fn save_inputs(
        &self,
        mesh_request_sha256: String,
        case_sha256: String,
        trial_size_m: Option<f64>,
        refined_at: Option<crate::RefinedPlace>,
    ) -> Result<(), SolveError> {
        let inputs = StoredInputs {
            version: INPUTS_VERSION,
            record_sha256: sha256_file(self.work_root().join(RECORD_FILE))?,
            mesh_request_sha256,
            case_sha256,
            trial_size_bits: trial_size_m.map(f64::to_bits),
            refined_at,
        };
        let bytes =
            serde_json::to_vec(&inputs).map_err(|error| SolveError::Failed(error.to_string()))?;
        Ok(replace_regular(
            &self.work_root().join(INPUTS_FILE),
            &bytes,
        )?)
    }

    pub(crate) fn staging(&self) -> Result<tempfile::TempDir, SolveError> {
        Ok(tempfile::Builder::new()
            .prefix(STAGED_PREFIX)
            .tempdir_in(self.work_root())?)
    }

    fn install_directory(&self, stage: StageName, staged: &Path) -> Result<(), SolveError> {
        let directory = self.directory(stage);
        match fs::symlink_metadata(&directory) {
            Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(&directory)?,
            Ok(_) => fs::remove_file(&directory)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        Ok(fs::rename(staged, &directory)?)
    }

    pub(crate) fn publish(
        &self,
        stage: StageName,
        signature: StageSignature,
        staged: tempfile::TempDir,
    ) -> Result<StageRecord, SolveError> {
        let artifact_sha256 = tree_sha256(staged.path())?;
        self.install_directory(stage, staged.path())?;
        Ok(StageRecord {
            stage,
            signature,
            artifact_sha256,
        })
    }

    fn remove_abandoned_staging(&self) -> Result<(), SolveError> {
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !is_abandoned_name(&name) {
                continue;
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}

pub(crate) fn stored_inputs(root: &Path) -> Option<StoredInputs> {
    let record = read_regular(&root.join(RECORD_FILE), RECORD_BYTES).ok()??;
    let inputs = read_regular(&root.join(INPUTS_FILE), RECORD_BYTES).ok()??;
    serde_json::from_slice(&inputs)
        .ok()
        .filter(|inputs: &StoredInputs| {
            inputs.version == INPUTS_VERSION && inputs.record_sha256 == sha256_bytes(&record)
        })
}

pub(crate) fn stored_stages(root: &Path) -> Result<Vec<StageRecord>, SolveError> {
    let Some(bytes) = read_regular(&root.join(RECORD_FILE), RECORD_BYTES)? else {
        return Ok(Vec::new());
    };
    let stored: StoreRecord =
        serde_json::from_slice(&bytes).map_err(|error| SolveError::Failed(error.to_string()))?;
    if stored.version != RECORD_VERSION {
        return Err(SolveError::Unsupported(format!(
            "stage record version {}",
            stored.version
        )));
    }
    Ok(stored.stages)
}

fn is_valid_run_dir_name(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix(RUN_DIR_PREFIX) else {
        return false;
    };
    suffix.len() == 6 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn owns_run_dir(run_path: &Path) -> io::Result<bool> {
    let marker = run_path.join(RUN_OWNER_FILE);
    if let Some(content) = read_regular(&marker, RECORD_BYTES)? {
        return Ok(content == RUN_OWNER_MARKER.as_bytes());
    }
    Ok(fs::read_dir(run_path)?.next().is_none())
}

fn remove_run_dir(run_path: &Path) -> io::Result<()> {
    if !is_directory(run_path)? {
        return Ok(());
    }
    for entry in fs::read_dir(run_path)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == RUN_OWNER_FILE {
            continue;
        }
        let empty_staging = is_managed_staging_dir_name(&name.to_string_lossy())
            && fs::remove_dir(entry.path()).is_ok();
        if !empty_staging {
            return Err(io::Error::other(format!(
                "{} is left in a run directory of Isogaze. Check it, delete it, then try again",
                entry.path().display()
            )));
        }
    }
    let marker = run_path.join(RUN_OWNER_FILE);
    if is_file(&marker)? {
        fs::remove_file(marker)?;
    }
    fs::remove_dir(run_path)
}

fn read_active_run(path: &Path) -> Option<ActiveRun> {
    let raw = read_regular(path, RECORD_BYTES).ok()??;
    serde_json::from_slice(&raw)
        .ok()
        .filter(|active: &ActiveRun| is_valid_run_dir_name(&active.run_dir))
}

fn ran_elsewhere(active: &ActiveRun, base_root: &Path, active_file: &Path) -> String {
    let used = active.temporary_directory.as_ref().map_or_else(
        || "another temporary directory".into(),
        |directory| format!("the temporary directory {}", directory.display()),
    );
    format!(
        "the stopped run kept {} in {used}, and not in {}. Set TMPDIR to that directory and run `isogaze project recover` again. If the directory no longer exists, remove any container that `docker ps --all --filter name=isogaze-` lists and no other run uses, delete {}, then try again",
        active.run_dir,
        base_root.display(),
        active_file.display()
    )
}

fn is_abandoned_name(name: &str) -> bool {
    name.starts_with(STAGED_PREFIX)
        || TEMPORARY_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

fn holds_only_an_interrupted_open(root: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(root)? {
        let name = entry?.file_name();
        let name = name.to_string_lossy();
        if name != LOCK_FILE && name != ACTIVE_STAGING_FILE && !is_abandoned_name(&name) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn not_a_store(root: &Path) -> SolveError {
    SolveError::Failed(format!(
        "{} exists and is not a stage store, so it was left unchanged",
        root.display()
    ))
}

pub(crate) fn declared(records: &[StageRecord]) -> Result<Option<GraphRevision>, SolveError> {
    if records.is_empty() {
        return Ok(None);
    }
    let stages = records
        .iter()
        .map(|record| record.stage.declare(&record.signature))
        .collect();
    revision(1, stages).map(Some)
}

pub(crate) fn revision(number: u64, stages: Vec<Stage>) -> Result<GraphRevision, SolveError> {
    GraphRevision::build_stages(number, stages)
        .map_err(|error| SolveError::Failed(error.to_string()))
}

pub(crate) fn tree_sha256(directory: &Path) -> io::Result<String> {
    let mut listing = String::new();
    for name in tree_files(directory)? {
        let digest = sha256_file(directory.join(&name))?;
        listing.push_str(&format!("{}:{name}:{digest}\n", name.len()));
    }
    Ok(sha256_bytes(listing.as_bytes()))
}

pub(crate) fn tree_files(directory: &Path) -> io::Result<Vec<String>> {
    let mut files = Vec::new();
    collect_files(directory, "", &mut files)?;
    files.sort_unstable();
    Ok(files)
}

fn collect_files(directory: &Path, prefix: &str, files: &mut Vec<String>) -> io::Result<()> {
    if !fs::symlink_metadata(directory)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a stage artifact must be a directory",
        ));
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().into_string().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "a stage file name is not UTF-8")
        })?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_files(&entry.path(), &format!("{prefix}{name}/"), files)?;
        } else if kind.is_file() {
            files.push(format!("{prefix}{name}"));
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a stage artifact holds a non-regular file",
            ));
        }
    }
    Ok(())
}

pub(crate) fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    let mut files = Vec::new();
    collect_files(source, "", &mut files)?;
    for name in files {
        let target = destination.join(&name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source.join(&name), target)?;
    }
    Ok(())
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, SolveError> {
    let mut bytes = Vec::new();
    File::open(path)?.take(DISK_BYTES).read_to_end(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|error| SolveError::Failed(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn publish(store: &StageStore, completed: &mut Vec<StageRecord>, stage: StageName) {
        let staged = store.staging().unwrap();
        fs::create_dir(staged.path().join("nested")).unwrap();
        fs::write(staged.path().join("nested/output"), stage.directory()).unwrap();
        let signature = StageSignature::new(stage, completed, &[b"input"]);
        completed.push(store.publish(stage, signature, staged).unwrap());
        store.save(completed).unwrap();
    }

    fn filled(root: &Path) -> (StageStore, Vec<StageRecord>) {
        let store = StageStore::open(root).unwrap();
        let mut completed = Vec::new();
        for stage in StageName::ALL {
            publish(&store, &mut completed, stage);
        }
        (store, completed)
    }

    #[test]
    fn a_damaged_artifact_drops_its_stage_and_every_later_one() {
        type Damage = fn(&Path);
        let damages: [Damage; 4] = [
            |mesh| fs::write(mesh.join("nested/output"), "changed").unwrap(),
            |mesh| fs::remove_file(mesh.join("nested/output")).unwrap(),
            |mesh| fs::write(mesh.join("extra"), "").unwrap(),
            |mesh| fs::remove_dir_all(mesh).unwrap(),
        ];
        for damage in damages {
            let root = tempfile::tempdir().unwrap();
            let (store, completed) = filled(&root.path().join("stages"));
            assert_eq!(store.intact(), completed);
            damage(&store.directory(StageName::Mesh));
            assert_eq!(store.intact(), completed[..1]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_artifact_file_is_not_intact() {
        let root = tempfile::tempdir().unwrap();
        let (store, completed) = filled(&root.path().join("stages"));
        let output = store.directory(StageName::Case).join("nested/output");
        let moved = root.path().join("moved");
        fs::rename(&output, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &output).unwrap();
        assert_eq!(store.intact(), completed[..2]);
    }

    #[test]
    fn an_unreadable_record_means_no_reuse() {
        let root = tempfile::tempdir().unwrap();
        let (store, _) = filled(&root.path().join("stages"));
        for text in ["", "{", r#"{"version":9,"stages":[]}"#] {
            fs::write(store.root.join(RECORD_FILE), text).unwrap();
            assert_eq!(store.intact(), []);
        }
    }

    #[test]
    fn one_run_holds_the_store_and_foreign_directories_are_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("stages");
        let first = StageStore::open(&path).unwrap();
        fs::create_dir(path.join("staged-left-by-a-crash")).unwrap();
        assert!(
            StageStore::open(&path)
                .unwrap_err()
                .to_string()
                .contains("another run")
        );
        drop(first);
        StageStore::open(&path).unwrap();
        assert!(!path.join("staged-left-by-a-crash").exists());

        let foreign = root.path().join("foreign");
        fs::create_dir_all(foreign.join("mesh")).unwrap();
        assert!(StageStore::open(&foreign).is_err());
        assert!(foreign.join("mesh").is_dir());
        assert!(!foreign.join(LOCK_FILE).exists());
    }

    #[test]
    fn signatures_separate_stages_inputs_and_upstream_changes() {
        let sign = |stage, completed: &[StageRecord], inputs: &[&[u8]]| {
            StageSignature::new(stage, completed, inputs)
        };
        let upstream = |signature| StageRecord {
            stage: StageName::Geometry,
            signature,
            artifact_sha256: String::new(),
        };
        let first = upstream(sign(StageName::Geometry, &[], &[b"a"]));
        let second = upstream(sign(StageName::Geometry, &[], &[b"b"]));
        let mesh = sign(
            StageName::Mesh,
            std::slice::from_ref(&first),
            &[b"ab", b"c"],
        );
        assert_eq!(
            mesh,
            sign(
                StageName::Mesh,
                std::slice::from_ref(&first),
                &[b"ab", b"c"]
            )
        );
        assert_ne!(mesh, sign(StageName::Mesh, &[second], &[b"ab", b"c"]));
        assert_ne!(
            mesh,
            sign(
                StageName::Mesh,
                std::slice::from_ref(&first),
                &[b"a", b"bc"]
            )
        );
        assert_ne!(mesh, sign(StageName::Case, &[first], &[b"ab", b"c"]));
    }

    #[test]
    fn a_lock_that_is_released_within_a_moment_does_not_stop_the_next_run() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("stages");
        drop(StageStore::open(&path).unwrap());
        let held = File::create(path.join(LOCK_FILE)).unwrap();
        held.try_lock().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(LOCK_PATIENCE / 5);
            drop(held);
        });
        StageStore::open(&path).unwrap();
        release.join().unwrap();
    }

    #[test]
    fn a_store_left_by_an_interrupted_first_run_is_recovered() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("stages");
        fs::create_dir_all(path.join("staged-stage")).unwrap();
        fs::write(path.join("staged-record"), "{").unwrap();
        let held = File::create(path.join(LOCK_FILE)).unwrap();
        held.try_lock().unwrap();
        let busy = StageStore::open(&path).unwrap_err().to_string();
        assert!(busy.contains("another run"), "{busy}");
        assert!(path.join("staged-stage").is_dir());
        drop(held);
        let store = StageStore::open(&path).unwrap();
        assert_eq!(store.intact(), []);
        assert!(path.join(RECORD_FILE).is_file());
        assert!(!path.join("staged-stage").exists());
        assert!(!path.join("staged-record").exists());

        for foreign in ["notes", "mesh", "record.json.bak"] {
            let path = root.path().join(foreign);
            fs::create_dir(&path).unwrap();
            fs::write(path.join(LOCK_FILE), "").unwrap();
            fs::create_dir(path.join("staged-kept")).unwrap();
            fs::write(path.join(foreign), "kept").unwrap();
            assert!(StageStore::open(&path).is_err(), "{foreign}");
            assert!(path.join(foreign).is_file() && path.join("staged-kept").is_dir());
        }
    }

    #[test]
    fn cached_case_without_engine_selection_is_invalid() {
        let legacy = StageSignature::at_revision(StageName::Case, 5, &[], &[b"duct"]);
        let current = StageSignature::new(StageName::Case, &[], &[b"duct"]);
        assert_ne!(current, legacy);
    }

    #[test]
    fn raising_a_stage_revision_changes_it_and_every_later_stage() {
        let at = |revision| StageRecord {
            stage: StageName::Geometry,
            signature: StageSignature::at_revision(StageName::Geometry, revision, &[], &[b"a"]),
            artifact_sha256: String::new(),
        };
        let revision = StageName::Geometry.revision();
        let (current, raised) = (at(revision), at(revision + 1));
        assert_eq!(
            current.signature,
            StageSignature::new(StageName::Geometry, &[], &[b"a"])
        );
        assert_ne!(current.signature, raised.signature);
        assert_ne!(
            StageSignature::new(StageName::Mesh, &[current], &[]),
            StageSignature::new(StageName::Mesh, &[raised], &[])
        );
    }

    #[cfg(unix)]
    #[test]
    fn active_staging_rejects_absolute_parent_symlink_and_unowned_dirs() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let fake_docker = temp.path().join("docker");
        fs::write(&fake_docker, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&fake_docker, fs::Permissions::from_mode(0o700)).unwrap();
        let fake_sock = temp.path().join("docker.sock");
        fs::write(&fake_sock, "").unwrap();
        let docker = crate::Docker::new(fake_docker, fake_sock);

        let victim_abs = temp.path().join("user-home");
        fs::create_dir(&victim_abs).unwrap();
        fs::write(victim_abs.join("important.txt"), "keep").unwrap();

        let base_root = temp.path().join("fake-tmp");
        fs::create_dir(&base_root).unwrap();
        let symlink_run = base_root.join("isogaze-run-sym123");
        std::os::unix::fs::symlink(&victim_abs, &symlink_run).unwrap();
        let unowned_run = base_root.join("isogaze-run-uno123");
        fs::create_dir(&unowned_run).unwrap();
        fs::write(unowned_run.join("user-note.txt"), "stay").unwrap();

        let store_dir = temp.path().join("project.json.stages");
        let store = StageStore::open(&store_dir).unwrap();
        for payload in [
            serde_json::json!({"staging_root": victim_abs}),
            serde_json::json!({"run_dir": victim_abs}),
            serde_json::json!({"run_dir": "../user-home"}),
            serde_json::json!({"run_dir": "isogaze-run-sym123"}),
            serde_json::json!({"run_dir": "isogaze-run-uno123"}),
        ] {
            fs::write(store_dir.join(ACTIVE_STAGING_FILE), payload.to_string()).unwrap();
            assert!(store.recover_containers_under(&docker, &base_root).is_err());
        }
        assert_eq!(
            fs::read_to_string(victim_abs.join("important.txt")).unwrap(),
            "keep"
        );
        assert_eq!(
            fs::read_to_string(unowned_run.join("user-note.txt")).unwrap(),
            "stay"
        );
    }

    #[cfg(unix)]
    #[test]
    fn staging_without_lock_file_is_never_treated_as_abandoned() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let fake_docker = temp.path().join("docker");
        fs::write(&fake_docker, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&fake_docker, fs::Permissions::from_mode(0o700)).unwrap();
        let fake_sock = temp.path().join("docker.sock");
        fs::write(&fake_sock, "").unwrap();
        let docker = crate::Docker::new(fake_docker, fake_sock);

        let live_no_lock = temp.path().join("isogaze-solve-live01");
        fs::create_dir(&live_no_lock).unwrap();
        fs::write(live_no_lock.join("work.txt"), "active").unwrap();

        let recovered = docker.recover_orphaned_staging(temp.path()).unwrap();
        assert!(recovered.is_empty());
        assert!(live_no_lock.join("work.txt").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn failed_docker_removal_preserves_staging_dir_and_returns_error() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let fake_docker = temp.path().join("docker");
        fs::write(
            &fake_docker,
            "#!/bin/sh\necho 'Cannot connect to the Docker daemon' >&2\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&fake_docker, fs::Permissions::from_mode(0o700)).unwrap();
        let fake_sock = temp.path().join("docker.sock");
        fs::write(&fake_sock, "").unwrap();
        let docker = crate::Docker::new(fake_docker, fake_sock);

        let orphan = temp.path().join("isogaze-solve-dead01");
        fs::create_dir(&orphan).unwrap();
        fs::write(orphan.join(".isogaze-staging.lock"), "").unwrap();

        let result = docker.recover_orphaned_staging(temp.path());
        assert!(result.is_err());
        assert!(orphan.is_dir());
    }

    #[cfg(unix)]
    struct Interrupted {
        temp: tempfile::TempDir,
        docker: crate::Docker,
        store: StageStore,
        run: PathBuf,
        staging: PathBuf,
    }

    #[cfg(unix)]
    impl Interrupted {
        fn new() -> Self {
            use std::os::unix::fs::PermissionsExt;
            let temp = tempfile::tempdir().unwrap();
            let program = temp.path().join("docker");
            fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
            let docker = crate::Docker::new(program, temp.path().join("docker.sock"));
            let store = StageStore::open(&temp.path().join("project.json.stages")).unwrap();
            let run = temp.path().join("tmp/isogaze-run-abc123");
            let staging = run.join("isogaze-solve-def456");
            fs::create_dir_all(staging.join("work")).unwrap();
            fs::write(run.join(RUN_OWNER_FILE), RUN_OWNER_MARKER).unwrap();
            fs::write(staging.join(".isogaze-staging.lock"), "").unwrap();
            fs::write(staging.join(".isogaze-staging-owner"), "isogaze-staging-v1").unwrap();
            fs::write(staging.join("work/field"), "1").unwrap();
            store.set_active_run_dir(&run).unwrap();
            Self {
                docker,
                store,
                run,
                staging,
                temp,
            }
        }

        fn recover(&self) -> Result<usize, String> {
            self.store
                .recover_containers_under(&self.docker, &self.temp.path().join("tmp"))
                .map(|recovered| recovered.len())
                .map_err(|error| error.to_string())
        }

        fn require_gone(&self) {
            assert!(!self.run.exists());
            assert!(!self.store.has_abandoned_containers());
        }
    }

    #[cfg(unix)]
    #[test]
    fn container_recovery_continues_after_a_crash_at_any_of_its_steps() {
        let complete = Interrupted::new();
        assert!(complete.store.release_run_dir(&complete.run).is_err());
        assert!(complete.store.has_abandoned_containers());
        assert_eq!(complete.recover(), Ok(1));
        complete.require_gone();
        assert_eq!(complete.recover(), Ok(0));

        let removals: [&[&str]; 6] = [
            &["work"],
            &["work", ".isogaze-staging.lock"],
            &["work", ".isogaze-staging.lock", ""],
            &["work", ".isogaze-staging.lock", "", "../.isogaze-run-owner"],
            &[
                "work",
                ".isogaze-staging.lock",
                "",
                "../.isogaze-run-owner",
                "..",
            ],
            &[],
        ];
        for removed in removals {
            let interrupted = Interrupted::new();
            for name in removed {
                let path = match *name {
                    "" => interrupted.staging.clone(),
                    ".." => interrupted.run.clone(),
                    "../.isogaze-run-owner" => interrupted.run.join(RUN_OWNER_FILE),
                    name => interrupted.staging.join(name),
                };
                if path.is_dir() {
                    fs::remove_dir_all(path).unwrap();
                } else {
                    fs::remove_file(path).unwrap();
                }
            }
            let recovered = interrupted.recover();
            assert!(recovered.is_ok(), "{removed:?}: {recovered:?}");
            interrupted.require_gone();
        }
    }

    #[cfg(unix)]
    #[test]
    fn container_recovery_keeps_its_record_while_a_staging_directory_is_in_use() {
        let interrupted = Interrupted::new();
        let lock = File::open(interrupted.staging.join(".isogaze-staging.lock")).unwrap();
        lock.lock().unwrap();
        for _ in 0..2 {
            let refused = interrupted.recover().unwrap_err();
            assert!(refused.contains("isogaze-solve-def456"), "{refused}");
            assert!(refused.contains("again"), "{refused}");
            assert!(interrupted.store.has_abandoned_containers());
            assert!(interrupted.run.join(RUN_OWNER_FILE).is_file());
        }
        drop(lock);
        assert_eq!(interrupted.recover(), Ok(1));
        interrupted.require_gone();
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_container_recovery_says_what_to_do() {
        let interrupted = Interrupted::new();
        fs::write(interrupted.run.join("notes.txt"), "mine").unwrap();
        let refused = interrupted.recover().unwrap_err();
        assert!(refused.contains("notes.txt"), "{refused}");
        assert!(refused.contains("delete"), "{refused}");
        assert!(interrupted.store.has_abandoned_containers());
        assert!(interrupted.run.join("notes.txt").is_file());
        fs::remove_file(interrupted.run.join("notes.txt")).unwrap();
        assert_eq!(interrupted.recover(), Ok(0));
        interrupted.require_gone();

        let interrupted = Interrupted::new();
        let record = interrupted.store.root.join(ACTIVE_STAGING_FILE);
        fs::write(&record, "{").unwrap();
        let refused = interrupted.recover().unwrap_err();
        assert!(refused.contains("active-staging.json"), "{refused}");
        assert!(refused.contains("delete"), "{refused}");
    }

    #[cfg(unix)]
    #[test]
    fn a_run_in_another_temporary_directory_keeps_its_record() {
        let interrupted = Interrupted::new();
        let other = interrupted.temp.path().join("other");
        fs::create_dir(&other).unwrap();
        let refused = interrupted
            .store
            .recover_containers_under(&interrupted.docker, &other)
            .unwrap_err()
            .to_string();
        let used = interrupted.run.parent().unwrap().canonicalize().unwrap();
        assert!(refused.contains(used.to_str().unwrap()), "{refused}");
        assert!(refused.contains("TMPDIR"), "{refused}");
        assert!(interrupted.store.has_abandoned_containers());
        assert!(interrupted.staging.join("work/field").is_file());
        assert_eq!(interrupted.recover(), Ok(1));
        interrupted.require_gone();
    }

    #[cfg(unix)]
    #[test]
    fn a_recorded_temporary_directory_is_never_used_for_a_deletion() {
        let interrupted = Interrupted::new();
        let record = interrupted.store.root.join(ACTIVE_STAGING_FILE);
        let elsewhere = tempfile::tempdir().unwrap();
        for run_dir in ["isogaze-run-abc123", "isogaze-run-zzz999"] {
            let content = serde_json::json!({
                "run_dir": run_dir,
                "temporary_directory": interrupted.run.parent().unwrap(),
            });
            fs::write(&record, content.to_string()).unwrap();
            assert!(
                interrupted
                    .store
                    .recover_containers_under(&interrupted.docker, elsewhere.path())
                    .is_err()
            );
            assert!(interrupted.staging.join("work/field").is_file());
        }
        fs::write(&record, r#"{"run_dir":"isogaze-run-zzz999"}"#).unwrap();
        assert!(interrupted.recover().unwrap_err().contains("TMPDIR"));
        assert!(record.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_cleanup_that_was_killed_after_it_removed_the_lock_file_is_finished() {
        for left in [&["work", "solver.log"][..], &["solver.log"], &[]] {
            let interrupted = Interrupted::new();
            fs::write(interrupted.staging.join("solver.log"), "log").unwrap();
            fs::remove_file(interrupted.staging.join(".isogaze-staging.lock")).unwrap();
            if !left.contains(&"work") {
                fs::remove_dir_all(interrupted.staging.join("work")).unwrap();
            }
            if !left.contains(&"solver.log") {
                fs::remove_file(interrupted.staging.join("solver.log")).unwrap();
            }
            assert_eq!(interrupted.recover(), Ok(1), "{left:?}");
            interrupted.require_gone();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_staging_directory_without_the_owner_marker_is_kept() {
        for marker in [None, Some("someone else")] {
            let interrupted = Interrupted::new();
            let owner = interrupted.staging.join(".isogaze-staging-owner");
            fs::remove_file(&owner).unwrap();
            if let Some(marker) = marker {
                fs::write(&owner, marker).unwrap();
            }
            let refused = interrupted.recover().unwrap_err();
            assert!(refused.contains("isogaze-solve-def456"), "{refused}");
            assert!(interrupted.staging.join("work/field").is_file());
            assert!(interrupted.store.has_abandoned_containers());
        }
    }
}
