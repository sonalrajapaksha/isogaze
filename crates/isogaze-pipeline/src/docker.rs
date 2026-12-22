use crate::{
    Case, DISK_BYTES, MEMORY_BYTES, PreparedCase, Progress, ProgressParser, Provenance, SolveError,
    SolveLimits, SolveResult, Solver, calculix, openfoam, prepared::Setup, verification,
};
use isogaze_core::{
    graph::{CancellationToken, StageOperation},
    project::sha256_file,
    resources::{ContainmentPolicy, MeasuredOutcome, SupervisedOutcome, supervise_process_with_io},
};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Debug)]
pub struct Docker {
    executable: PathBuf,
    socket: PathBuf,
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
            solver.image(),
        ]);
        let (exit, output) = bounded_command(command, cancellation, "Docker image inspection")?;
        if !successful(&exit) {
            return Err(SolveError::Unavailable(format!(
                "local Docker image {}: {:?}: {}",
                solver.image(),
                exit.outcome,
                output.trim()
            )));
        }
        let reported = output.trim();
        let required = platform(solver);
        if reported != required {
            return Err(SolveError::Unsupported(format!(
                "Docker image {} is {reported}; this connector requires {required}",
                solver.image()
            )));
        }
        Ok(solver.version())
    }

    pub fn execute(
        &self,
        stage: &StageOperation,
        case: &Case,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
    ) -> Result<SolveResult, SolveError> {
        self.execute_with_progress(stage, case, staging_root, limits, cancellation, |_| {})
    }

    pub fn execute_with_progress(
        &self,
        stage: &StageOperation,
        case: &Case,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
        report: impl FnMut(Progress) + Send,
    ) -> Result<SolveResult, SolveError> {
        let prepared = PreparedCase::structured(case.clone())?;
        self.execute_prepared(stage, &prepared, staging_root, limits, cancellation, report)
    }

    pub fn execute_prepared(
        &self,
        stage: &StageOperation,
        case: &PreparedCase,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
        mut report: impl FnMut(Progress) + Send,
    ) -> Result<SolveResult, SolveError> {
        let started = Instant::now();
        if *stage != case.stage()? {
            return Err(SolveError::InvalidCase(
                "stage declaration does not match this case".into(),
            ));
        }
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let solver = case.solver();
        self.discover(solver, cancellation)?;
        let staging = tempfile::Builder::new()
            .prefix("isogaze-solve-")
            .tempdir_in(staging_root.canonicalize()?)?;
        let input = staging.path().join("input");
        let work = staging.path().join("work");
        let config = staging.path().join("docker");
        for path in [&input, &work, &config] {
            fs::create_dir(path)?;
        }
        let script = case.write(&input)?;
        let thresholds = verification::thresholds(case);
        let logfile = staging.path().join("solver.log");
        let platform = platform(solver);
        let name = staging.path().file_name().unwrap().to_str().unwrap();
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
            "--cpus=1",
            "--log-driver=none",
            "--memory",
            &MEMORY_BYTES.to_string(),
            "--memory-swap",
            &MEMORY_BYTES.to_string(),
            "--user",
            &container_user(),
            "--workdir=/work",
            "--env=HOME=/tmp",
            "--env=LC_ALL=C",
            "--env=OMP_NUM_THREADS=1",
            "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=16m",
            "--ulimit",
            &format!("fsize={DISK_BYTES}:{DISK_BYTES}"),
            "--mount",
            &mount(&input, "/input", true)?,
            "--mount",
            &mount(&work, "/work", false)?,
            "--entrypoint=/bin/bash",
            solver.image(),
            "-c",
            r#"timeout --kill-after=1s "$1" /bin/bash -ec "$2"
status=$?
if test -r /sys/fs/cgroup/memory.peak; then
    read -r peak < /sys/fs/cgroup/memory.peak
    printf 'isogaze_container_peak_bytes %s\n' "$peak"
fi
exit "$status""#,
            "isogaze",
            &format!("{:.3}s", limits.wall_time.as_secs_f64().max(0.001)),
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
            let mut remove = self.command(&config);
            remove.args(["rm", "--force", name]);
            let _ = bounded_command(
                remove,
                &CancellationToken::default(),
                "Docker container removal",
            );
            let (_, detail) = created?;
            return Err(SolveError::Failed(format!(
                "container creation failed: {detail}"
            )));
        }

        let mut attach = self.command(&config);
        attach.args(["start", "--attach", name]);
        let termination = CancellationToken::default();
        if cancellation.is_cancelled() {
            termination.cancel();
        }
        let timed_out = AtomicBool::new(false);
        let disk_full = AtomicBool::new(false);
        let (done, stop_watch) = mpsc::channel();
        let run = std::thread::scope(|scope| {
            let (termination, timed_out, disk_full, staging) =
                (&termination, &timed_out, &disk_full, &staging);
            scope.spawn(move || {
                let mut parser = ProgressParser::default();
                let mut line = String::new();
                while matches!(
                    stop_watch.recv_timeout(Duration::from_millis(10)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    if cancellation.is_cancelled() {
                        termination.cancel();
                        return;
                    }
                    if started.elapsed() >= limits.wall_time {
                        timed_out.store(true, Ordering::Relaxed);
                        termination.cancel();
                        return;
                    }
                    if tree_bytes(staging.path()).is_ok_and(|bytes| bytes > DISK_BYTES) {
                        disk_full.store(true, Ordering::Relaxed);
                        termination.cancel();
                        return;
                    }
                    if let Some(event) = latest_progress(&mut log_reader, &mut parser, &mut line) {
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
        let mut remove = self.command(&config);
        remove.args(["rm", "--force", name]);
        let (removed, detail) = bounded_command(
            remove,
            &CancellationToken::default(),
            "Docker container removal",
        )?;
        if !successful(&removed) {
            return Err(SolveError::Failed(format!(
                "container cleanup failed: {detail}"
            )));
        }
        let exit = run?;
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        if timed_out.load(Ordering::Relaxed)
            || matches!(exit.outcome, SupervisedOutcome::Exited(status) if status.code() == Some(124))
        {
            return Err(SolveError::Budget("wall time".into()));
        }
        if disk_full.load(Ordering::Relaxed) || tree_bytes(staging.path())? > DISK_BYTES {
            return Err(SolveError::Budget("staging bytes".into()));
        }
        require_regular_tree(staging.path())?;
        if exit.over_limit {
            return Err(SolveError::Budget("Docker client memory".into()));
        }
        let log = String::from_utf8_lossy(&fs::read(&logfile)?).into_owned();
        let SupervisedOutcome::Exited(status) = exit.outcome else {
            return Err(SolveError::Cancelled);
        };
        if status.code() == Some(78) {
            return Err(SolveError::Unsupported(format!(
                "expected {} {}",
                solver.image(),
                solver.version()
            )));
        }
        if !status.success() {
            let lines = log.lines().collect::<Vec<_>>();
            let start = lines
                .iter()
                .rposition(|line| line.contains("FATAL") || line.contains("*ERROR"))
                .unwrap_or_else(|| lines.len().saturating_sub(12));
            return Err(SolveError::Failed(
                lines[start..]
                    .iter()
                    .take(18)
                    .copied()
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }
        let generation = stage.content_signature().max(1);
        let (dataset, evidence, source_digest) = match &case.setup {
            Setup::Flow(setup) => openfoam::read(setup, &work, &log, generation)?,
            Setup::Solid(setup) => {
                let (dataset, evidence) = calculix::read(setup, &work, &log, generation)?;
                (dataset, evidence, sha256_file(work.join("beam.frd"))?)
            }
        };
        let mut parser = ProgressParser::default();
        let progress: Vec<_> = log.lines().filter_map(|line| parser.line(line)).collect();
        let inputs = match &case.setup {
            Setup::Flow(setup) => isogaze_verify::VerificationInputs::SimpleFoamLaminarDuct(
                openfoam::verification_inputs(setup, &dataset, &log, &progress, &evidence),
            ),
            Setup::Solid(setup) => isogaze_verify::VerificationInputs::CalculixLinearCantilever(
                calculix::verification_inputs(
                    setup,
                    &dataset,
                    &log,
                    &evidence,
                    Some(calculix::read_equilibrium_residual(setup, &work)?),
                )?,
            ),
        };
        let verification_report =
            verification::report(case, thresholds, inputs, source_digest, generation)?;
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let solver_wall_ms = log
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
            .ok_or_else(|| SolveError::Failed("missing solver timing".into()))?;
        let container_peak_bytes = log.lines().rev().find_map(|line| {
            line.strip_prefix("isogaze_container_peak_bytes ")?
                .parse()
                .ok()
        });
        Ok(SolveResult {
            dataset,
            verification_report,
            progress,
            evidence,
            log,
            provenance: Provenance {
                solver,
                version: solver.version(),
                image: solver.image(),
                platform,
                host_os: std::env::consts::OS,
                container_memory_limit_bytes: MEMORY_BYTES,
                staging_limit_bytes: DISK_BYTES,
                wall_time_limit_ms: limits.wall_time.as_millis(),
                case: case.document.clone(),
                mesh_sha256: case.mesh_sha256.clone(),
                exit_code: status.code().unwrap_or_default(),
                solver_wall_ms,
                connector_wall_ms: started.elapsed().as_millis().saturating_sub(solver_wall_ms),
                docker_client_peak_bytes: exit.peak_footprint,
                container_peak_bytes,
            },
        })
    }
}

fn latest_progress(
    reader: &mut BufReader<File>,
    parser: &mut ProgressParser,
    line: &mut String,
) -> Option<Progress> {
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
        if let Some(event) = parser.line(line) {
            latest = Some(event);
        }
    }
    latest
}

fn platform(solver: Solver) -> &'static str {
    match solver {
        Solver::Calculix => "linux/amd64",
        Solver::OpenFoam if cfg!(target_arch = "aarch64") => "linux/arm64",
        Solver::OpenFoam => "linux/amd64",
    }
}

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

fn tree_bytes(path: &Path) -> io::Result<u64> {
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

fn require_regular_tree(path: &Path) -> io::Result<()> {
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
