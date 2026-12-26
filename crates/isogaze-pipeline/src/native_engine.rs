use crate::{
    Progress, ProgressParser, SolveError, SolveLimits, Solver,
    docker::{ContainerRun, Staging, latest_progress, require_regular_tree, tree_bytes},
    engine_store::StoredEngine,
    stage_store::copy_tree,
};
use isogaze_core::{
    confinement::FilesystemConfinement,
    graph::CancellationToken,
    resources::{ContainmentPolicy, supervise_filesystem_process_with_io},
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};

struct NativeRun<'a, R> {
    work: PathBuf,
    filesystem: FilesystemConfinement,
    runtime: PathBuf,
    log: PathBuf,
    limits: SolveLimits,
    start: Instant,
    cancel: &'a CancellationToken,
    report: R,
    peak_bytes: Option<u64>,
    input_bytes: u64,
    staging_peak: u64,
}

impl StoredEngine {
    pub(crate) fn run(
        &self,
        solver: Solver,
        staging: &Staging,
        limits: SolveLimits,
        start: Instant,
        cancel: &CancellationToken,
        report: impl FnMut(Progress) + Send,
    ) -> Result<ContainerRun, SolveError> {
        if !FilesystemConfinement::available() {
            return Err(SolveError::Unsupported(
                "native engine needs filesystem and process confinement on this host".into(),
            ));
        }
        #[cfg(target_os = "linux")]
        if unsafe { libc::geteuid() } == 0 {
            return Err(SolveError::Unsupported(
                "native engine execution requires a regular account on Linux".into(),
            ));
        }
        let work = staging.work().canonicalize()?;
        let private = work.parent().expect("work is under its staging directory");
        let snapshot = self.snapshot(staging)?;
        let runtime = snapshot.path().to_path_buf();
        let mut run = NativeRun {
            filesystem: FilesystemConfinement {
                readable: Vec::new(),
                runtime: vec![runtime.clone()],
                staging: work.clone(),
            },
            log: private.join("native-engine.log"),
            work,
            runtime,
            limits,
            start,
            cancel,
            report,
            peak_bytes: None,
            input_bytes: tree_bytes(&staging.input())?,
            staging_peak: 0,
        };
        copy_tree(&staging.input(), &run.work)?;
        let exit_code = match solver {
            Solver::Calculix => run.calculix()?,
            Solver::OpenFoam => run.openfoam()?,
            Solver::Elmer | Solver::CodeAster => {
                return Err(SolveError::Unsupported(
                    "the stored solver requires its pinned Linux container".into(),
                ));
            }
        };
        require_regular_tree(&run.work)?;
        let log = fs::read_to_string(&run.log)?;
        Ok(ContainerRun {
            exit_code,
            log,
            docker_client_peak_bytes: None,
            container_peak_bytes: run.peak_bytes,
            container_cpu: None,
            staging_peak_bytes: run.staging_peak,
        })
    }
}

impl<R: FnMut(Progress) + Send> NativeRun<'_, R> {
    fn calculix(&mut self) -> Result<i32, SolveError> {
        let version = self.capture("ccx", &["-v"], false)?;
        if !version
            .lines()
            .any(|line| line.trim() == "This is Version 2.23")
        {
            return Err(SolveError::Unsupported("expected CalculiX 2.23".into()));
        }
        let start = Instant::now();
        if self.work.join("heat.inp").is_file() {
            let exit = self.command("ccx", &["-i", "heat"], true)?;
            if exit != 0 {
                return Ok(exit);
            }
            require_regular_tree(&self.work)?;
            transfer_temperatures(&self.work)?;
        }
        let exit = self.command("ccx", &["-i", "beam"], true)?;
        self.record_time(start)?;
        Ok(exit)
    }

    fn openfoam(&mut self) -> Result<i32, SolveError> {
        let convection = self.work.join("0/T").is_file();
        let solver = if convection {
            "buoyantBoussinesqSimpleFoam"
        } else {
            "simpleFoam"
        };
        let version = self.capture(solver, &["-help"], true)?;
        if !version.contains("2412") {
            return Err(SolveError::Unsupported("expected OpenFOAM 2412".into()));
        }
        let start = Instant::now();
        if self.work.join("system/blockMeshDict").is_file() {
            self.capture("blockMesh", &[], true)?;
        }
        self.capture("checkMesh", &["-constant"], true)?;
        let exit = self.command(solver, &[], true)?;
        self.record_time(start)?;
        if exit != 0 {
            return Ok(exit);
        }
        let latest = self.capture("foamListTimes", &["-latestTime"], true)?;
        let time = latest
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| {
                line.parse::<f64>()
                    .is_ok_and(|value| value.is_finite() && value >= 0.)
            })
            .ok_or_else(|| SolveError::Failed("OpenFOAM did not write a time directory".into()))?;
        if convection {
            let fields = self.work.join("cell_fields");
            fs::create_dir(&fields)?;
            for name in ["p", "U", "T"] {
                fs::rename(self.work.join(time).join(name), fields.join(name))?;
            }
            return Ok(0);
        }
        let patches = fs::read_to_string(self.work.join("patches"))?;
        for field in ["p", "U"] {
            let file = format!("{time}/{field}");
            for patch in patches.lines() {
                let key = format!("boundaryField.{patch}.type");
                let condition =
                    self.capture("foamDictionary", &[&file, "-entry", &key, "-value"], true)?;
                writeln!(
                    self.log_writer()?,
                    "isogaze_patch_condition {patch} {field} {}",
                    condition.trim()
                )?;
            }
        }
        if self.work.join("polyhedra").is_file() {
            let fields = self.work.join("cell_fields");
            fs::create_dir(&fields)?;
            for field in ["p", "U"] {
                fs::rename(self.work.join(time).join(field), fields.join(field))?;
            }
        } else {
            self.capture(
                "foamToVTK",
                &[
                    "-ascii",
                    "-latestTime",
                    "-no-boundary",
                    "-no-point-data",
                    "-fields",
                    "(p U)",
                ],
                true,
            )?;
            for item in fs::read_dir(self.work.join("VTK"))? {
                let file = item?.path().join("internal.vtu");
                if file.is_file() {
                    let text = fs::read_to_string(&file)?;
                    if let Some(start) = text.find("<FieldData>")
                        && let Some(end) = text[start..].find("</FieldData>")
                    {
                        let after = start + end + "</FieldData>".len();
                        fs::write(file, format!("{}{}", &text[..start], &text[after..]))?;
                    }
                }
            }
        }
        Ok(0)
    }

    fn log_writer(&self) -> io::Result<File> {
        OpenOptions::new().create(true).append(true).open(&self.log)
    }

    fn record_time(&self, start: Instant) -> io::Result<()> {
        writeln!(
            self.log_writer()?,
            "isogaze_compute_seconds {:.3}",
            start.elapsed().as_secs_f64()
        )
    }

    fn capture(
        &mut self,
        program: &str,
        args: &[&str],
        require_success: bool,
    ) -> Result<String, SolveError> {
        let start = self.log_writer()?.metadata()?.len();
        let exit = self.command(program, args, false)?;
        let output = fs::read(&self.log)?;
        let output = String::from_utf8_lossy(&output[start as usize..]).into_owned();
        if exit != 0 && require_success {
            return Err(SolveError::Failed(format!(
                "{program} exited with {exit}: {}",
                output.lines().rev().take(6).collect::<Vec<_>>().join("\n")
            )));
        }
        Ok(output)
    }

    fn command(&mut self, program: &str, args: &[&str], stream: bool) -> Result<i32, SolveError> {
        if self.cancel.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        if self.start.elapsed() >= self.limits.wall_time {
            return Err(self.limits.exceeded());
        }
        let executable = self.runtime.join("bin").join(program);
        if !executable.is_file() {
            return Err(SolveError::Unavailable(format!(
                "native engine does not contain {program}"
            )));
        }
        let log = self.log_writer()?;
        let stderr = log.try_clone()?;
        let mut reader = BufReader::new(File::open(&self.log)?);
        reader.seek(SeekFrom::End(0))?;
        let termination = CancellationToken::default();
        let (finished, running) = mpsc::channel();
        let work = &self.work;
        let log_path = &self.log;
        let report = &mut self.report;
        let cancellation = self.cancel;
        let start = self.start;
        let limits = self.limits;
        let input_bytes = self.input_bytes;
        let library_path = env_search_path(&self.runtime)?;
        let filesystem = &self.filesystem;
        let runtime = &self.runtime;
        let thread_limit = limits.cores.to_string();
        let (result, stop, peak) = std::thread::scope(|scope| {
            let stop_token = &termination;
            let watch = scope.spawn(move || {
                let mut line = String::new();
                let mut peak = 0;
                let mut parser = ProgressParser::default();
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    running.recv_timeout(Duration::from_millis(10))
                {
                    let error = if cancellation.is_cancelled() {
                        Some(SolveError::Cancelled)
                    } else if start.elapsed() >= limits.wall_time {
                        Some(limits.exceeded())
                    } else {
                        match check_disk(work, log_path, input_bytes, limits.disk_bytes.get()) {
                            Ok(bytes) => {
                                peak = peak.max(bytes);
                                None
                            }
                            Err(error) => Some(error),
                        }
                    };
                    if let Some(error) = error {
                        stop_token.cancel();
                        return (Some(error), peak);
                    }
                    if stream
                        && let Some(progress) =
                            latest_progress(&mut reader, &mut |line| parser.line(line), &mut line)
                    {
                        report(progress);
                    }
                }
                (None, peak)
            });
            let exit = supervise_filesystem_process_with_io(
                &executable,
                filesystem,
                &termination,
                ContainmentPolicy {
                    grace_period: Duration::from_millis(400),
                    ..Default::default()
                },
                Some(limits.memory_bytes.get()),
                |cmd| {
                    cmd.env_clear()
                        .env("HOME", work)
                        .env("TMPDIR", work)
                        .env("LC_ALL", "C")
                        .env("OMP_NUM_THREADS", &thread_limit)
                        .env("OMP_THREAD_LIMIT", &thread_limit)
                        .env("OPENBLAS_NUM_THREADS", &thread_limit)
                        .env("VECLIB_MAXIMUM_THREADS", &thread_limit)
                        .env("CCX_NPROC_RESULTS", &thread_limit)
                        .env("CCX_NPROC_EQUATION_SOLVER", &thread_limit)
                        .env("CCX_NPROC_STIFFNESS", &thread_limit)
                        .env("LD_LIBRARY_PATH", &library_path)
                        .env("DYLD_LIBRARY_PATH", &library_path)
                        .env("WM_PROJECT_DIR", runtime)
                        .env("WM_PROJECT_VERSION", "v2412")
                        .env("FOAM_ETC", runtime.join("etc"))
                        .args(args);
                    constrain_process(cmd, limits)?;
                    Ok(())
                },
                |cmd| {
                    cmd.stdout(log).stderr(stderr);
                },
            );
            let _ = finished.send(());
            let (stop, peak) = watch.join().expect("native engine monitor does not panic");
            (exit, stop, peak)
        });
        if let Some(error) = stop {
            return Err(error);
        }
        self.staging_peak = self.staging_peak.max(peak).max(check_disk(
            work,
            log_path,
            input_bytes,
            limits.disk_bytes.get(),
        )?);
        if self.cancel.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let result = result?;
        self.peak_bytes = self.peak_bytes.max(result.peak_footprint);
        if result.over_limit {
            return Err(SolveError::Budget("native engine memory".into()));
        }
        Ok(result.status.and_then(|status| status.code()).unwrap_or(-1))
    }
}

fn transfer_temperatures(work: &Path) -> Result<(), SolveError> {
    let invalid =
        || SolveError::Failed("CalculiX returned an incomplete nodal temperature table".into());
    let mut deck = BufReader::new(File::open(work.join("heat.inp"))?).lines();
    let expected = loop {
        match deck.next().transpose()? {
            Some(line) if line == "*NSET,NSET=_NODES,GENERATE" => {
                let bounds = deck.next().transpose()?.ok_or_else(invalid)?;
                break bounds
                    .split(',')
                    .nth(1)
                    .and_then(|field| field.trim().parse::<usize>().ok())
                    .filter(|&count| count > 0)
                    .ok_or_else(invalid)?;
            }
            Some(_) => {}
            None => return Err(invalid()),
        }
    };
    let mut lines = BufReader::new(File::open(work.join("heat.dat"))?).lines();
    loop {
        match lines.next().transpose()? {
            Some(line) if line.starts_with(" temperatures for set _NODES ") => break,
            Some(_) => {}
            None => return Err(invalid()),
        }
    }
    let mut include = BufWriter::new(
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(work.join("temperature.inc"))?,
    );
    writeln!(include, "*TEMPERATURE")?;
    let mut seen = 0;
    for line in lines {
        let line = line?;
        if line.trim().is_empty() {
            if seen > 0 {
                break;
            }
            continue;
        }
        let mut fields = line.split_whitespace();
        let node = fields.next().and_then(|value| value.parse::<usize>().ok());
        let temperature = fields.next().ok_or_else(invalid)?;
        seen += 1;
        if node != Some(seen)
            || seen > expected
            || fields.next().is_some()
            || !temperature.parse::<f64>().is_ok_and(f64::is_finite)
        {
            return Err(invalid());
        }
        writeln!(include, "{seen},{temperature}")?;
    }
    if seen != expected {
        return Err(invalid());
    }
    include.flush()?;
    Ok(())
}

fn check_disk(work: &Path, log: &Path, input_bytes: u64, maximum: u64) -> Result<u64, SolveError> {
    let size = tree_bytes(work)?
        .saturating_add(log.metadata()?.len())
        .saturating_add(input_bytes);
    if size > maximum {
        return Err(SolveError::Budget("staging bytes".into()));
    }
    Ok(size)
}

fn env_search_path(runtime: &Path) -> Result<std::ffi::OsString, SolveError> {
    std::env::join_paths([
        runtime.join("lib"),
        runtime.join("lib/dummy"),
        runtime.join("lib/elmersolver"),
    ])
    .map_err(|error| SolveError::Unsupported(format!("native library path: {error}")))
}

#[cfg(any(target_os = "linux", all(unix, test)))]
fn user_task_ceiling(
    root: &Path,
    uid: libc::uid_t,
    read_status: impl Fn(PathBuf) -> io::Result<Vec<u8>>,
) -> io::Result<libc::rlim_t> {
    let mut ceiling = 64;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        let bytes = match read_status(entry.path().join("status")) {
            Ok(bytes) => bytes,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) || error.raw_os_error() == Some(libc::ESRCH) =>
            {
                continue;
            }
            Err(error) => return Err(error),
        };
        let status = String::from_utf8_lossy(&bytes);
        let first = |key: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(key)?.split_ascii_whitespace().next())
        };
        if first("Uid:").and_then(|id| id.parse().ok()) == Some(uid) {
            let count = first("Threads:")
                .and_then(|n| n.parse::<libc::rlim_t>().ok())
                .ok_or_else(|| io::Error::other("missing task count for the solver user"))?;
            ceiling += count;
        }
    }
    Ok(ceiling)
}

#[cfg(unix)]
fn constrain_process(command: &mut Command, limits: SolveLimits) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    #[cfg(target_os = "linux")]
    let ceiling = user_task_ceiling(Path::new("/proc"), unsafe { libc::getuid() }, fs::read)?;
    #[cfg(not(target_os = "linux"))]
    let ceiling = 64;
    unsafe {
        command.pre_exec(move || {
            let file_size = libc::rlimit {
                rlim_cur: limits.disk_bytes.get() as libc::rlim_t,
                rlim_max: limits.disk_bytes.get() as libc::rlim_t,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &file_size) != 0 {
                return Err(io::Error::last_os_error());
            }
            let mut processes = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_NPROC, &mut processes) != 0 {
                return Err(io::Error::last_os_error());
            }
            processes.rlim_cur = processes.rlim_cur.min(ceiling);
            processes.rlim_max = processes.rlim_cur;
            if libc::setrlimit(libc::RLIMIT_NPROC, &processes) != 0 {
                return Err(io::Error::last_os_error());
            }
            #[cfg(target_os = "linux")]
            {
                let mut cores: libc::cpu_set_t = std::mem::zeroed();
                let size = std::mem::size_of_val(&cores);
                if libc::sched_getaffinity(0, size, &mut cores) != 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut selected: libc::cpu_set_t = std::mem::zeroed();
                let requested = limits.cores.get() as usize;
                let mut count = 0;
                for core in (0..libc::CPU_SETSIZE as usize)
                    .filter(|&core| libc::CPU_ISSET(core, &cores))
                    .take(requested)
                {
                    libc::CPU_SET(core, &mut selected);
                    count += 1;
                }
                if count != requested {
                    return Err(io::Error::other(
                        "the native process affinity cannot fit the granted cores",
                    ));
                }
                if libc::sched_setaffinity(0, size, &selected) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn constrain_process(_command: &mut Command, _limits: SolveLimits) -> io::Result<()> {
    Ok(())
}

#[cfg(all(unix, test))]
#[test]
fn linux_process_quota_counts_existing_threads_of_the_real_user() {
    let root = tempfile::tempdir().unwrap();
    for (pid, uid, threads) in [("1", 501, 65), ("2", 501, 5), ("3", 101, 48)] {
        let dir = root.path().join(pid);
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("status"),
            format!("Uid:\t{uid} 501 501 501\nThreads:\t{threads}\n"),
        )
        .unwrap();
    }
    assert_eq!(user_task_ceiling(root.path(), 501, fs::read).unwrap(), 134);
}

#[cfg(all(unix, test))]
#[test]
fn linux_process_quota_skips_a_task_that_exits_during_the_status_read() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("1")).unwrap();
    fs::create_dir(root.path().join("2")).unwrap();
    let ceiling = user_task_ceiling(root.path(), 501, |path| {
        if path.ends_with("1/status") {
            return Err(io::Error::from_raw_os_error(libc::ESRCH));
        }
        Ok(b"Uid:\t501 501 501 501\nThreads:\t5\n".to_vec())
    });
    assert_eq!(ceiling.unwrap(), 69);
    let failure = user_task_ceiling(root.path(), 501, |_| {
        Err(io::Error::from_raw_os_error(libc::EIO))
    });
    assert_eq!(failure.unwrap_err().raw_os_error(), Some(libc::EIO));
}
