use crate::{
    AdmittedCase, Continuation, MEMORY_BYTES, Progress, ProgressParser, Provenance, Solution,
    SolveError, SolveLimits, Solver, calculix, checkpoint::Checkpoint, convergence,
    interior_drop::behind_uniform_inlet, openfoam, prepared::Setup, verification::ResultSources,
};
use crate::{CaseDocument, Evidence, flow_outputs};
use crate::{EngineDigest, engine_store::StoredEngine};
use isogaze_core::{
    graph::{CancellationToken, StageOperation},
    resources::{ContainmentPolicy, MeasuredOutcome, SupervisedOutcome, supervise_process_with_io},
    sidecar::{open_regular, read_regular},
};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const STAGING_LOCK_FILE: &str = ".isogaze-staging.lock";
const STAGING_OWNER_FILE: &str = ".isogaze-staging-owner";
const STAGING_OWNER_MARKER: &str = "isogaze-staging-v1";
const SEEN_LOG_BYTES: usize = 1 << 20;
const SOLVE_STAGING_PREFIX: &str = "isogaze-solve-";
pub(crate) const MESH_STAGING_PREFIX: &str = "isogaze-mesh-";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecoveredStaging {
    pub container_name: String,
    pub staging_path: PathBuf,
    pub container_removed: bool,
}

#[derive(Debug, Default)]
pub(crate) struct StagingRecovery {
    pub recovered: Vec<RecoveredStaging>,
    pub in_use: Vec<PathBuf>,
}

#[derive(Debug)]
pub struct Docker {
    executable: PathBuf,
    socket: PathBuf,
}

#[derive(Clone, Copy)]
enum SolveRoute<'a> {
    Docker(&'a Docker),
    Native(&'a StoredEngine),
}

impl Docker {
    pub fn local() -> Result<Self, SolveError> {
        let executable = std::env::var_os("PATH")
            .into_iter()
            .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
            .filter(|path| path.is_absolute())
            .map(|path| path.join("docker"))
            .find(|path| path.is_file())
            .ok_or_else(|| SolveError::Unavailable("Docker CLI was not found on PATH".into()))?;
        let socket = PathBuf::from("/var/run/docker.sock");
        let socket = if socket.exists() {
            socket
        } else {
            std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".docker/run/docker.sock"))
                .filter(|path| path.is_absolute())
                .unwrap_or(socket)
        };
        Ok(Self::new(executable, socket))
    }

    pub fn new(executable: PathBuf, socket: PathBuf) -> Self {
        Self { executable, socket }
    }

    fn command(&self, config: &Path) -> Command {
        let mut command = Command::new(&self.executable);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .arg("--config")
            .arg(config)
            .arg("--host")
            .arg(format!("unix://{}", self.socket.display()));
        command
    }

    pub fn discover(
        &self,
        solver: Solver,
        cancellation: &CancellationToken,
    ) -> Result<&'static str, SolveError> {
        self.require_image(solver.image(), platform(solver), cancellation)?;
        Ok(solver.version())
    }

    pub(crate) fn require_image(
        &self,
        image: &str,
        required: &str,
        cancellation: &CancellationToken,
    ) -> Result<(), SolveError> {
        if !self.executable.is_absolute()
            || !self.executable.is_file()
            || !self.socket.is_absolute()
            || !self.socket.exists()
        {
            return Err(SolveError::Unavailable(
                "local Docker executable or socket is missing".into(),
            ));
        }
        if !cfg!(unix) {
            return Err(SolveError::Unsupported(
                "solver process supervision requires Unix".into(),
            ));
        }
        let config = tempfile::tempdir()?;
        let mut command = self.command(config.path());
        command.args([
            "image",
            "inspect",
            "--format",
            "{{.Os}}/{{.Architecture}}",
            image,
        ]);
        let (exit, output) = bounded_command(command, cancellation, "Docker image inspection")?;
        if !successful(&exit) {
            return Err(SolveError::Unavailable(format!(
                "local Docker image {image}: {:?}: {}",
                exit.outcome,
                output.trim()
            )));
        }
        let reported = output.trim();
        if reported != required {
            return Err(SolveError::Unsupported(format!(
                "Docker image {image} is {reported}; this connector requires {required}"
            )));
        }
        Ok(())
    }

    pub fn solve(
        &self,
        stage: &StageOperation,
        case: &AdmittedCase,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
        report: impl FnMut(Progress) + Send,
    ) -> Result<Solution, SolveError> {
        self.solve_continuing(
            stage,
            case,
            staging_root,
            limits,
            cancellation,
            Continuation::default(),
            report,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn solve_continuing(
        &self,
        stage: &StageOperation,
        case: &AdmittedCase,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
        continuation: Continuation<'_>,
        report: impl FnMut(Progress) + Send,
    ) -> Result<Solution, SolveError> {
        if *stage != case.case().stage()? {
            return Err(SolveError::InvalidCase(
                "stage declaration does not match this case".into(),
            ));
        }
        Self::solve_input_on_route(
            SolveRoute::Docker(self),
            stage.content_signature(),
            case,
            |input| case.case().write(input).map(str::to_owned),
            staging_root,
            limits,
            cancellation,
            continuation,
            report,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub(crate) fn solve_input(
        docker: impl FnOnce() -> Result<Self, SolveError>,
        signature: u64,
        case: &AdmittedCase,
        write_input: impl FnOnce(&Path) -> Result<String, SolveError>,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
        engine: Option<&StoredEngine>,
        report: impl FnMut(Progress) + Send,
    ) -> Result<Solution, SolveError> {
        let client;
        let route = match engine {
            Some(engine) => SolveRoute::Native(engine),
            None => {
                client = docker()?;
                SolveRoute::Docker(&client)
            }
        };
        Self::solve_input_on_route(
            route,
            signature,
            case,
            write_input,
            staging_root,
            limits,
            cancellation,
            Continuation::default(),
            report,
        )
    }

    pub fn solve_from_store(
        digest: &EngineDigest,
        stage: &StageOperation,
        case: &AdmittedCase,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
        report: impl FnMut(Progress) + Send,
    ) -> Result<Solution, SolveError> {
        use std::hash::{DefaultHasher, Hash, Hasher};

        if *stage != case.case().stage()? {
            return Err(SolveError::InvalidCase(
                "stage declaration does not match this case".into(),
            ));
        }
        let engine = StoredEngine::open(digest, case.case().solver())?;
        let mut signature = DefaultHasher::new();
        (stage.content_signature(), digest.as_str()).hash(&mut signature);
        Self::solve_input_on_route(
            SolveRoute::Native(&engine),
            signature.finish(),
            case,
            |input| case.case().write(input).map(str::to_owned),
            staging_root,
            limits,
            cancellation,
            Continuation::default(),
            report,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn solve_input_on_route(
        route: SolveRoute<'_>,
        signature: u64,
        case: &AdmittedCase,
        write_input: impl FnOnce(&Path) -> Result<String, SolveError>,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
        continuation: Continuation<'_>,
        mut report: impl FnMut(Progress) + Send,
    ) -> Result<Solution, SolveError> {
        let started = Instant::now();
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let case = case.case();
        let mut limits = limits;
        let refined_fatigue = if let Setup::General(connector) = &case.setup
            && let Some(refined) = connector.fatigue_refinement()?
        {
            let refined = refined.admit()?;
            let write: &dyn Fn(&Path) -> Result<String, SolveError> =
                &|input| refined.case().write(input).map(str::to_owned);
            let quiet: &mut (dyn FnMut(Progress) + Send) = &mut |_| {};
            let solution = Self::solve_input_on_route(
                route,
                refined.case().stage()?.content_signature(),
                &refined,
                write,
                staging_root,
                limits,
                cancellation,
                Continuation::default(),
                quiet,
            )?;
            limits.wall_time =
                limits
                    .wall_time
                    .checked_sub(started.elapsed())
                    .ok_or_else(|| {
                        SolveError::InvalidCase(
                            "Fatigue refinement exhausted the solve time".into(),
                        )
                    })?;
            let crate::Evidence::General(evidence) = solution.evidence else {
                return Err(SolveError::InvalidCase(
                    "Missing refined fatigue evidence".into(),
                ));
            };
            Some(evidence.details)
        } else {
            None
        };
        limits.validate_host(staging_root)?;
        let engine = match route {
            SolveRoute::Docker(_) => None,
            SolveRoute::Native(engine) => Some(engine),
        };
        let solver = engine.map_or_else(|| case.solver(), |engine| engine.solver);
        limits.require_engine_minimum(solver)?;
        let stored_docker = engine
            .filter(|entry| entry.containerized)
            .map(|_| Self::local())
            .transpose()?;
        let docker = match route {
            SolveRoute::Docker(docker) => Some(docker),
            SolveRoute::Native(_) => stored_docker.as_ref(),
        };
        if let Some(docker) = docker {
            docker.discover(solver, cancellation)?;
        }
        case.require_storable_result(solver)?;
        let staging = Staging::new(staging_root, SOLVE_STAGING_PREFIX)?;
        let work = staging.work();
        let script = if solver == Solver::CodeAster {
            let Setup::General(connector) = &case.setup else {
                return Err(SolveError::Unsupported(
                    "Code_Aster needs a version 3 solid case.".into(),
                ));
            };
            connector.write_aster(&staging.input())?.to_owned()
        } else if solver == Solver::Elmer {
            let Setup::General(connector) = &case.setup else {
                return Err(SolveError::Unsupported(
                    "Elmer requires a version 3 case".into(),
                ));
            };
            let input = staging.input();
            let script = connector.write_elmer(&input)?;
            script.to_owned()
        } else {
            write_input(&staging.input())?
        };
        let runtime = engine
            .filter(|entry| entry.containerized)
            .map(|entry| entry.snapshot(&staging))
            .transpose()?;
        let platform = platform(solver);
        let checkpoint =
            Checkpoint::prepare(continuation, solver, platform, &staging, limits, &script)?;
        report(crate::solve_estimate(
            case,
            limits,
            None,
            engine.map(|engine| &engine.digest),
        ));
        let seen = std::sync::Mutex::new(String::new());
        let mut attempt = || match docker {
            None => engine.expect("a direct solve has a stored engine").run(
                solver,
                &staging,
                limits,
                started,
                cancellation,
                &mut report,
            ),
            Some(docker) => {
                let mut live = ProgressParser::default();
                docker.run_container(
                    &ContainerJob {
                        image: solver.image(),
                        version: solver.version(),
                        platform,
                        script: &script,
                        staging: &staging,
                        runtime: runtime.as_ref().map(|tree| tree.path()),
                        packages: None,
                        started,
                        limits,
                    },
                    cancellation,
                    |line| {
                        let mut seen = seen.lock().expect("no holder of the log can panic");
                        if seen.len() > SEEN_LOG_BYTES {
                            seen.clear();
                        }
                        seen.push_str(line);
                        seen.push('\n');
                        live.line(line)
                    },
                    &mut report,
                )
            }
        };
        let mut run = attempt().map_err(|error| match &checkpoint {
            Some(checkpoint)
                if matches!(
                    error,
                    SolveError::Cancelled | SolveError::WallTimeExceeded { .. }
                ) =>
            {
                checkpoint.interruption(
                    error,
                    &work,
                    started.elapsed().as_millis() as u64,
                    limits.disk_bytes.get(),
                )
            }
            None if solver == Solver::Calculix => match &case.setup {
                Setup::General(connector) => convergence::explain_time_limit(
                    error,
                    &seen.lock().expect("no holder of the log can panic"),
                    &staging,
                    |index| connector.contact_name(index),
                ),
                _ => error,
            },
            _ => error,
        })?;
        let mut repairs = Vec::new();
        if run.exit_code != 0
            && checkpoint.is_none()
            && solver == Solver::Calculix
            && let Setup::General(connector) = &case.setup
        {
            (run, repairs) = convergence::repair(
                run,
                &staging,
                limits,
                |index| connector.contact_name(index),
                attempt,
            )?;
        }
        if run.exit_code != 0 {
            return Err(run.failure(limits));
        }
        if let Some(checkpoint) = &checkpoint {
            checkpoint.complete(&work, limits.disk_bytes.get())?;
        }
        let solver_wall_ms = run.compute_wall_ms()? as u64;
        let ContainerRun {
            log,
            exit_code,
            docker_client_peak_bytes,
            container_peak_bytes,
            container_cpu: _,
            staging_peak_bytes,
        } = run;
        let generation = signature.max(1);
        let (dataset, evidence, sources, equilibrium_residual) = match &case.setup {
            Setup::Flow(setup) => {
                let (dataset, mut evidence, digest) =
                    openfoam::read(setup, &work, &log, generation)?;
                if let (
                    CaseDocument::General(general),
                    Evidence::Pipe {
                        patches, outputs, ..
                    },
                ) = (case.document(), &mut evidence)
                {
                    *outputs = flow_outputs::read(general, patches, setup.whole_to_modelled())?;
                }
                (dataset, evidence, ResultSources::single(digest), None)
            }
            Setup::Solid(setup) => {
                let (dataset, evidence) = calculix::read(setup, &work, &log, generation)?;
                let residual = calculix::read_equilibrium_residual(setup, &work)?;
                let sources = ResultSources::calculix(&work)?;
                (dataset.into(), evidence, sources, Some(residual))
            }
            Setup::General(connector) => {
                let result = if solver == Solver::CodeAster {
                    connector.read_aster(&work, &log, generation)?
                } else if solver == Solver::Elmer {
                    connector.read_elmer(&work, &log, generation)?
                } else {
                    connector.read(&work, &log, generation)?
                };
                if let (
                    crate::general_evidence::AnalysisEvidence::Fatigue(base),
                    Some(crate::general_evidence::AnalysisEvidence::Fatigue(fine)),
                ) = (&result.evidence.details, refined_fatigue)
                    && base.unresolved_peak(&fine)
                {
                    return Err(SolveError::InvalidCase(format!(
                        "fatigue.singular-corner: stress at {} rises from {:.8e} Pa to {:.8e} Pa on refinement. Life is refused until the local stress converges.",
                        fine.singular_cause,
                        base.stress_peak.as_ref().map_or(0.0, |p| p.von_mises_pa),
                        fine.stress_peak.as_ref().map_or(0.0, |p| p.von_mises_pa)
                    )));
                }
                (
                    result.dataset,
                    crate::Evidence::General(result.evidence),
                    result.sources,
                    None,
                )
            }
        };
        let interior_pressure_drop = match &case.setup {
            Setup::Flow(setup) => behind_uniform_inlet(setup, &work, &evidence),
            Setup::Solid(_) | Setup::General(_) => None,
        };
        let mut parser = ProgressParser::default();
        let progress = log.lines().filter_map(|line| parser.line(line)).collect();
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        Ok(Solution {
            dataset,
            progress,
            evidence,
            interior_pressure_drop,
            log,
            provenance: Provenance {
                solver,
                version: solver.version().into(),
                image: engine.map_or_else(
                    || solver.image().into(),
                    |engine| format!("stored:sha256:{}", engine.digest.as_str()),
                ),
                engine_sha256: engine.map(|engine| engine.digest.clone()),
                platform: engine.map_or_else(|| platform.into(), |engine| engine.platform.clone()),
                host_os: std::env::consts::OS.into(),
                cpu_cores: limits.cores.get(),
                container_memory_limit_bytes: limits.memory_bytes.get(),
                staging_limit_bytes: limits.disk_bytes.get(),
                staging_peak_bytes: Some(staging_peak_bytes),
                continuation: checkpoint.and_then(Checkpoint::continued_run),
                repairs,
                wall_time_limit_ms: limits.wall_time.as_millis() as u64,
                case: case.document.clone(),
                mesh_sha256: case.mesh_sha256.clone(),
                supporting_sha256: sources.supporting_sha256().clone(),
                exit_code,
                solver_wall_ms,
                connector_wall_ms: (started.elapsed().as_millis() as u64)
                    .saturating_sub(solver_wall_ms),
                docker_client_peak_bytes,
                container_peak_bytes,
            },
            identity: sources.identity(generation),
            equilibrium_residual,
        })
    }

    pub(crate) fn run_container<P>(
        &self,
        job: &ContainerJob,
        cancellation: &CancellationToken,
        mut parse: impl FnMut(&str) -> Option<P> + Send,
        mut report: impl FnMut(P) + Send,
    ) -> Result<ContainerRun, SolveError> {
        let &ContainerJob {
            image,
            version,
            platform,
            script,
            staging,
            runtime,
            packages,
            started,
            limits,
        } = job;
        let wall_time = limits.wall_time;
        let memory_bytes = limits.memory_bytes.get();
        let disk_bytes = limits.disk_bytes.get();
        let staging = staging.root.path();
        let config = staging.join("docker");
        self.check_capacity(&config, limits, cancellation)?;
        let runtime_bytes = runtime.map(tree_bytes).transpose()?.unwrap_or_default();
        let staged_bytes = || tree_bytes(staging).map(|bytes| bytes.saturating_sub(runtime_bytes));
        let initial_bytes = staged_bytes()?;
        if initial_bytes > disk_bytes {
            return Err(SolveError::Budget("staging bytes".into()));
        }
        let logfile = staging.join("solver.log");
        let name = staging.file_name().unwrap().to_str().unwrap();
        let mut create = self.command(&config);
        create.args([
            "create",
            "--pull=never",
            "--name",
            name,
            "--platform",
            platform,
            "--init",
            "--network=none",
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--pids-limit=64",
            &format!("--cpus={}", limits.cores),
            "--log-driver=none",
            "--memory",
            &memory_bytes.to_string(),
            "--memory-swap",
            &memory_bytes.to_string(),
            "--user",
            &container_user(),
            "--workdir=/work",
            "--env=HOME=/tmp",
            "--env=LC_ALL=C",
            &format!("--env=OMP_NUM_THREADS={}", limits.cores),
            &format!("--env=CCX_NPROC_RESULTS={}", limits.cores),
            &format!("--env=CCX_NPROC_STIFFNESS={}", limits.cores),
            "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=16m",
            "--ulimit",
            &format!("fsize={disk_bytes}:{disk_bytes}"),
            "--mount",
            &mount(&job.staging.input(), "/input", true)?,
            "--mount",
            &mount(&job.staging.work(), "/work", false)?,
        ]);
        if let Some(path) = runtime.or(packages) {
            create.args(["--mount", &mount(path, "/engine", true)?]);
        }
        create.args([
            "--entrypoint=/bin/bash",
            image,
            "-c",
            r#"timeout --kill-after=1s "$1" /bin/bash -ec "$2"
status=$?
if test -r /sys/fs/cgroup/memory.peak; then
    read -r peak < /sys/fs/cgroup/memory.peak
    printf 'isogaze_container_peak_bytes %s\n' "$peak"
fi
if test -r /sys/fs/cgroup/cpu.stat; then
    read -r _ used < /sys/fs/cgroup/cpu.stat
    printf 'isogaze_container_cpu_us %s\n' "$used"
fi
exit "$status""#,
            "isogaze",
            &format!("{:.3}s", wall_time.as_secs_f64().max(0.001)),
            script,
        ]);
        let log = File::create(&logfile)?;
        let stderr = log.try_clone()?;
        let mut log_reader = BufReader::new(File::open(&logfile)?);
        let created = bounded_command(
            create,
            &CancellationToken::default(),
            "Docker container creation",
        );
        if !matches!(&created, Ok((exit, _)) if successful(exit)) {
            let removed = self.remove_container(&config, name);
            let cause = match created {
                Ok((_, detail)) => {
                    SolveError::Failed(format!("container creation failed: {}", detail.trim()))
                }
                Err(error) => error,
            };
            let Err(left) = removed else {
                return Err(cause);
            };
            job.staging.keep.store(true, Ordering::Relaxed);
            return Err(SolveError::Failed(format!("{cause}. {left}")));
        }

        let mut attach = self.command(&config);
        attach.args(["start", "--attach", name]);
        let termination = CancellationToken::default();
        if cancellation.is_cancelled() {
            termination.cancel();
        }
        let timed_out = AtomicBool::new(false);
        let disk_full = AtomicBool::new(false);
        let staging_peak = AtomicU64::new(initial_bytes);
        let (done, stop_watch) = mpsc::channel();
        let run = std::thread::scope(|scope| {
            let (termination, timed_out, disk_full) = (&termination, &timed_out, &disk_full);
            let staging_peak = &staging_peak;
            scope.spawn(move || {
                let mut line = String::new();
                while matches!(
                    stop_watch.recv_timeout(Duration::from_millis(10)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    if cancellation.is_cancelled() {
                        termination.cancel();
                        return;
                    }
                    if started.elapsed() >= wall_time {
                        timed_out.store(true, Ordering::Relaxed);
                        termination.cancel();
                        return;
                    }
                    if let Ok(bytes) = staged_bytes() {
                        staging_peak.fetch_max(bytes, Ordering::Relaxed);
                        if bytes > disk_bytes {
                            disk_full.store(true, Ordering::Relaxed);
                            termination.cancel();
                            return;
                        }
                    }
                    if let Some(event) = latest_progress(&mut log_reader, &mut parse, &mut line) {
                        report(event);
                    }
                }
            });
            let result = supervise_process_with_io(
                &mut attach,
                termination,
                ContainmentPolicy {
                    grace_period: Duration::from_millis(400),
                    ..Default::default()
                },
                Some(MEMORY_BYTES),
                |command| {
                    command.stdout(log).stderr(stderr);
                },
            );
            let _ = done.send(());
            result
        });
        self.remove_container(&config, name).inspect_err(|_| {
            job.staging.keep.store(true, Ordering::Relaxed);
        })?;
        let exit = run?;
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        if timed_out.load(Ordering::Relaxed)
            || matches!(exit.outcome, SupervisedOutcome::Exited(status) if status.code() == Some(124))
        {
            return Err(limits.exceeded());
        }
        let staging_peak_bytes = staging_peak.into_inner().max(staged_bytes()?);
        if disk_full.load(Ordering::Relaxed) || staging_peak_bytes > disk_bytes {
            return Err(SolveError::Budget("staging bytes".into()));
        }
        require_regular_tree(staging)?;
        if exit.over_limit {
            return Err(SolveError::Budget("Docker client memory".into()));
        }
        let log = String::from_utf8_lossy(&fs::read(&logfile)?).into_owned();
        let SupervisedOutcome::Exited(status) = exit.outcome else {
            return Err(SolveError::Cancelled);
        };
        if status.code() == Some(78) {
            return Err(SolveError::Unsupported(format!(
                "expected {image} {version}"
            )));
        }
        let measured = |name: &str| -> Option<u64> {
            log.lines()
                .rev()
                .find_map(|line| line.strip_prefix(name)?.trim().parse().ok())
        };
        let container_peak_bytes = measured("isogaze_container_peak_bytes ");
        let container_cpu = measured("isogaze_container_cpu_us ").map(Duration::from_micros);
        Ok(ContainerRun {
            log,
            exit_code: status.code().unwrap_or(-1),
            docker_client_peak_bytes: exit.peak_footprint,
            container_peak_bytes,
            container_cpu,
            staging_peak_bytes,
        })
    }

    fn check_capacity(
        &self,
        config: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
    ) -> Result<(), SolveError> {
        if limits.cores.get() == 1 && limits.memory_bytes.get() <= MEMORY_BYTES {
            return Ok(());
        }
        let [cores, memory] = self.capacity(config, cancellation)?;
        if u64::from(limits.cores.get()) > cores || limits.memory_bytes.get() > memory {
            return Err(SolveError::Budget(format!(
                "the solve requests {} cores and {} bytes of memory but Docker has {cores} cores and {memory} bytes of memory",
                limits.cores, limits.memory_bytes
            )));
        }
        Ok(())
    }

    pub fn memory_bytes(&self, cancellation: &CancellationToken) -> Result<u64, SolveError> {
        let config = tempfile::tempdir()?;
        self.capacity(config.path(), cancellation)
            .map(|[_, memory]| memory)
    }

    fn capacity(
        &self,
        config: &Path,
        cancellation: &CancellationToken,
    ) -> Result<[u64; 2], SolveError> {
        let mut command = self.command(config);
        command.args(["info", "--format", "{{.NCPU}} {{.MemTotal}}"]);
        let (exit, output) = bounded_command(command, cancellation, "Docker capacity inspection")?;
        let capacity = output
            .split_whitespace()
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>();
        let Ok(capacity) = capacity else {
            return Err(SolveError::Unavailable(
                "could not read Docker capacity".into(),
            ));
        };
        let Ok(capacity) = <[u64; 2]>::try_from(capacity) else {
            return Err(SolveError::Unavailable(
                "could not read Docker capacity".into(),
            ));
        };
        if !successful(&exit) {
            return Err(SolveError::Unavailable(
                "could not inspect Docker capacity".into(),
            ));
        }
        Ok(capacity)
    }

    fn remove_container(&self, config: &Path, name: &str) -> Result<bool, SolveError> {
        let mut remove = self.command(config);
        remove.args(["rm", "--force", name]);
        let (exit, detail) = bounded_command(
            remove,
            &CancellationToken::default(),
            "Docker container removal",
        )?;
        if successful(&exit) {
            Ok(true)
        } else if detail.contains("No such container") {
            Ok(false)
        } else {
            Err(SolveError::Failed(format!(
                "could not remove container {name}: {}. Start Docker, then run `isogaze project recover`",
                detail.trim()
            )))
        }
    }

    pub fn recover_orphaned_staging(
        &self,
        staging_root: &Path,
    ) -> Result<Vec<RecoveredStaging>, SolveError> {
        self.recover_staging(staging_root)
            .map(|recovery| recovery.recovered)
    }

    pub(crate) fn recover_staging(
        &self,
        staging_root: &Path,
    ) -> Result<StagingRecovery, SolveError> {
        let mut recovery = StagingRecovery::default();
        if !is_directory(staging_root)? {
            return Ok(recovery);
        }
        for entry in fs::read_dir(staging_root)? {
            let entry = entry?;
            let path = entry.path();
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !is_managed_staging_dir_name(&name) || !is_directory(&path)? {
                continue;
            }
            if !owns_staging(&path)? {
                continue;
            }
            let lock = open_regular(
                OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true),
                &path.join(STAGING_LOCK_FILE),
            )?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => {
                    recovery.in_use.push(path);
                    continue;
                }
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
            let config = tempfile::tempdir()?;
            let container_removed = self.remove_container(config.path(), &name)?;
            remove_staging(&path, lock)?;
            recovery.recovered.push(RecoveredStaging {
                container_name: name,
                staging_path: path,
                container_removed,
            });
        }
        Ok(recovery)
    }
}

pub(crate) fn is_directory(path: &Path) -> io::Result<bool> {
    has_type(path, fs::FileType::is_dir)
}

pub(crate) fn is_file(path: &Path) -> io::Result<bool> {
    has_type(path, fs::FileType::is_file)
}

fn has_type(path: &Path, expected: impl FnOnce(&fs::FileType) -> bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(expected(&metadata.file_type())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn owns_staging(path: &Path) -> io::Result<bool> {
    let limit = STAGING_OWNER_MARKER.len() as u64;
    match read_regular(&path.join(STAGING_OWNER_FILE), limit) {
        Ok(Some(marker)) => Ok(marker == STAGING_OWNER_MARKER.as_bytes()),
        Ok(None) => holds_only_its_lock(path),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Ok(false),
        Err(error) => Err(error),
    }
}

fn holds_only_its_lock(path: &Path) -> io::Result<bool> {
    let mut locked = false;
    for entry in fs::read_dir(path)? {
        if entry?.file_name() != STAGING_LOCK_FILE {
            return Ok(false);
        }
        locked = true;
    }
    Ok(locked)
}

fn remove_if_file(path: &Path) -> io::Result<()> {
    if is_file(path)? {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn remove_staging(path: &Path, lock: File) -> io::Result<()> {
    for name in ["input", "work", "docker"] {
        let child = path.join(name);
        if is_directory(&child)? {
            fs::remove_dir_all(&child)?;
        }
    }
    remove_if_file(&path.join("solver.log"))?;
    drop(lock);
    remove_if_file(&path.join(STAGING_LOCK_FILE))?;
    remove_if_file(&path.join(STAGING_OWNER_FILE))?;
    fs::remove_dir(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "{} holds files that Isogaze did not write. Check them, delete the directory, then try again: {error}",
                path.display()
            ),
        )
    })
}

pub(crate) fn is_managed_staging_dir_name(name: &str) -> bool {
    let suffix = name
        .strip_prefix(SOLVE_STAGING_PREFIX)
        .or_else(|| name.strip_prefix(MESH_STAGING_PREFIX));
    suffix.is_some_and(|rest| rest.len() == 6 && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(crate) struct Staging {
    root: tempfile::TempDir,
    keep: AtomicBool,
    lock: Option<File>,
}

impl Drop for Staging {
    fn drop(&mut self) {
        if self.keep.load(Ordering::Relaxed) {
            self.root.disable_cleanup(true);
        } else if let Some(lock) = self.lock.take() {
            let _ = remove_staging(self.root.path(), lock);
        }
    }
}

impl Staging {
    pub(crate) fn new(root: &Path, prefix: &str) -> Result<Self, SolveError> {
        let tempdir = tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(root.canonicalize()?)?;
        let lock_path = tempdir.path().join(STAGING_LOCK_FILE);
        let lock = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => SolveError::Failed("staging directory lock is busy".into()),
            TryLockError::Error(err) => SolveError::Io(err),
        })?;
        fs::write(
            tempdir.path().join(STAGING_OWNER_FILE),
            STAGING_OWNER_MARKER,
        )?;
        for name in ["input", "work", "docker"] {
            fs::create_dir(tempdir.path().join(name))?;
        }
        Ok(Self {
            root: tempdir,
            keep: AtomicBool::new(false),
            lock: Some(lock),
        })
    }

    pub(crate) fn name(&self) -> &str {
        self.root.path().file_name().unwrap().to_str().unwrap()
    }

    pub(crate) fn runtime_root(&self) -> PathBuf {
        self.root.path().join("docker")
    }

    pub(crate) fn input(&self) -> PathBuf {
        self.root.path().join("input")
    }

    pub(crate) fn work(&self) -> PathBuf {
        self.root.path().join("work")
    }
}

pub(crate) struct ContainerJob<'a> {
    pub image: &'a str,
    pub version: &'a str,
    pub platform: &'a str,
    pub script: &'a str,
    pub staging: &'a Staging,
    pub runtime: Option<&'a Path>,
    pub packages: Option<&'a Path>,
    pub started: Instant,
    pub limits: SolveLimits,
}

pub(crate) struct ContainerRun {
    pub log: String,
    pub exit_code: i32,
    pub docker_client_peak_bytes: Option<u64>,
    pub container_peak_bytes: Option<u64>,
    pub container_cpu: Option<Duration>,
    pub staging_peak_bytes: u64,
}

impl ContainerRun {
    pub(crate) fn failure(&self, limits: SolveLimits) -> SolveError {
        if self.exit_code == KILLED_EXIT
            && self
                .container_peak_bytes
                .is_some_and(|peak| peak >= limits.memory_bytes.get() / 100 * 99)
        {
            return SolveError::Budget(format!(
                "container memory: the program needs more than its limit of {} MB. Raise the memory limit, or use larger elements away from the places that matter",
                limits.memory_bytes.get() / 1_000_000
            ));
        }
        let lines = self.log.lines().collect::<Vec<_>>();
        let start = lines
            .iter()
            .rposition(|line| line.contains("FATAL") || line.contains("*ERROR"))
            .unwrap_or_else(|| lines.len().saturating_sub(12));
        SolveError::Failed(
            lines[start..]
                .iter()
                .take(18)
                .copied()
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    pub(crate) fn compute_wall_ms(&self) -> Result<u128, SolveError> {
        self.log
            .lines()
            .rev()
            .find_map(|line| {
                let seconds: f64 = line
                    .strip_prefix("isogaze_compute_seconds ")?
                    .parse()
                    .ok()?;
                Duration::try_from_secs_f64(seconds)
                    .ok()
                    .map(|value| value.as_millis())
            })
            .ok_or_else(|| SolveError::Failed("missing compute timing".into()))
    }
}

pub(crate) fn latest_progress<P>(
    reader: &mut BufReader<File>,
    parse: &mut impl FnMut(&str) -> Option<P>,
    line: &mut String,
) -> Option<P> {
    let mut latest = None;
    loop {
        line.clear();
        let Ok(bytes) = reader.read_line(line) else {
            break;
        };
        if bytes == 0 {
            break;
        }
        if !line.ends_with('\n') {
            let _ = reader.seek(SeekFrom::Current(-(bytes as i64)));
            break;
        }
        if let Some(event) = parse(line) {
            latest = Some(event);
        }
    }
    latest
}

pub(crate) fn platform(solver: Solver) -> &'static str {
    match solver {
        Solver::Calculix | Solver::CodeAster => "linux/amd64",
        Solver::OpenFoam | Solver::Elmer => native_platform(),
    }
}

pub(crate) const fn native_platform() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "linux/arm64"
    } else {
        "linux/amd64"
    }
}

const KILLED_EXIT: i32 = 137;
const DOCKER_CONTROL_TIMEOUT: Duration = Duration::from_secs(30);

fn bounded_command(
    mut command: Command,
    cancellation: &CancellationToken,
    action: &str,
) -> Result<(MeasuredOutcome, String), SolveError> {
    let mut output = tempfile::tempfile()?;
    let stdout = output.try_clone()?;
    let stderr = output.try_clone()?;
    let stop = CancellationToken::default();
    let (done, wait) = mpsc::channel();
    let exit = std::thread::scope(|scope| {
        let stop = &stop;
        scope.spawn(move || {
            let started = Instant::now();
            while matches!(
                wait.recv_timeout(Duration::from_millis(10)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                if cancellation.is_cancelled() || started.elapsed() >= DOCKER_CONTROL_TIMEOUT {
                    stop.cancel();
                    return;
                }
            }
        });
        let result = supervise_process_with_io(
            &mut command,
            stop,
            ContainmentPolicy {
                grace_period: Duration::ZERO,
                ..Default::default()
            },
            Some(MEMORY_BYTES),
            |command| {
                command.stdout(stdout).stderr(stderr);
            },
        );
        let _ = done.send(());
        result
    })?;
    if cancellation.is_cancelled() {
        return Err(SolveError::Cancelled);
    }
    if exit.over_limit {
        return Err(SolveError::Budget(format!("{action} memory")));
    }
    if matches!(exit.outcome, SupervisedOutcome::Cancelled { .. }) {
        return Err(SolveError::Unavailable(format!(
            "{action} exceeded {} seconds",
            DOCKER_CONTROL_TIMEOUT.as_secs()
        )));
    }
    output.rewind()?;
    let mut bytes = Vec::new();
    output.take(8192).read_to_end(&mut bytes)?;
    Ok((exit, String::from_utf8_lossy(&bytes).into_owned()))
}

fn successful(exit: &MeasuredOutcome) -> bool {
    matches!(exit.outcome, SupervisedOutcome::Exited(status) if status.success())
}

fn mount(path: &Path, target: &str, read_only: bool) -> Result<String, SolveError> {
    let path = path
        .to_str()
        .filter(|p| !p.contains([',', '"', '\r', '\n']))
        .ok_or_else(|| {
            SolveError::Unsupported("staging path cannot be represented as a Docker bind".into())
        })?;
    let mode = if read_only { ",readonly" } else { "" };
    Ok(format!("type=bind,source={path},target={target}{mode}"))
}

#[cfg(unix)]
fn container_user() -> String {
    unsafe { format!("{}:{}", libc::geteuid(), libc::getegid()) }
}

#[cfg(not(unix))]
fn container_user() -> String {
    String::new()
}

pub(crate) fn tree_bytes(path: &Path) -> io::Result<u64> {
    let Some(entries) = unless_vanished(fs::read_dir(path))? else {
        return Ok(0);
    };
    entries.into_iter().try_fold(0_u64, |sum, entry| {
        let Some(entry) = unless_vanished(entry)? else {
            return Ok(sum);
        };
        let Some(meta) = unless_vanished(entry.path().symlink_metadata())? else {
            return Ok(sum);
        };
        let bytes = if meta.is_dir() {
            tree_bytes(&entry.path())?
        } else if meta.is_file() {
            meta.len()
        } else {
            0
        };
        Ok(sum.saturating_add(bytes))
    })
}

fn unless_vanished<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

pub(crate) fn require_regular_tree(path: &Path) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            require_regular_tree(&entry.path())?;
        } else if !kind.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "non-regular file in solver staging",
            ));
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::{require_regular_tree, tree_bytes};
    use std::{
        fs,
        os::unix::fs::symlink,
        sync::atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn files_vanishing_during_measurement_are_skipped() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("kept"), [0; 7]).unwrap();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    for index in 0..64 {
                        let path = root.path().join(format!("sed{index}"));
                        let _ = fs::write(&path, []);
                        let _ = fs::remove_file(&path);
                    }
                }
            });
            let measured: Vec<_> = (0..2000).map(|_| tree_bytes(root.path())).collect();
            done.store(true, Ordering::Relaxed);
            for bytes in measured {
                assert_eq!(bytes.unwrap(), 7);
            }
        });
    }

    #[test]
    fn non_regular_entries_count_as_zero() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("kept"), [0; 7]).unwrap();
        symlink(root.path().join("kept"), root.path().join("link")).unwrap();
        symlink(root.path().join("absent"), root.path().join("dangling")).unwrap();
        assert_eq!(tree_bytes(root.path()).unwrap(), 7);
        assert!(require_regular_tree(root.path()).is_err());
    }
}
