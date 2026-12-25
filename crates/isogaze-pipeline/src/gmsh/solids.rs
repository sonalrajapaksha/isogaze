use super::{
    CURVED, ENVELOPE, GMSH_IMAGE, GMSH_VERSION, MESH, MeshJob, PLACES, RELOCATE, REPAIR, msh,
    read_bounded,
};
use crate::{
    DISK_BYTES, Docker, MeshQuality, SolveError, SolveLimits, VolumeMesh,
    cad::packages::EnginePackages,
    docker::{ContainerJob, MESH_STAGING_PREFIX, Staging, native_platform},
};
use isogaze_core::graph::CancellationToken;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

const RUNNER: &str = include_str!("solids.py");
pub(super) const PROGRAMS: [&str; 7] = [RELOCATE, CURVED, REPAIR, PLACES, MESH, ENVELOPE, RUNNER];
const PROGRAM: &str = "FloatTetwild_bin";
const START_AND_READING: Duration = Duration::from_millis(1500);

pub(crate) struct SolidJob {
    pub job: MeshJob,
    pub skin: Vec<u8>,
}

pub(crate) struct SolidMesh {
    pub mesh: VolumeMesh,
    pub quality: MeshQuality,
    pub log: String,
}

pub(crate) struct SolidMeshes {
    pub meshes: Vec<Result<SolidMesh, SolveError>>,
    pub log: String,
    pub compute_wall_ms: u64,
    pub container_peak_bytes: Option<u64>,
    pub container_cpu: Option<Duration>,
}

impl Docker {
    pub(crate) fn mesh_solids(
        &self,
        jobs: &[SolidJob],
        envelope_mesher: Option<&EnginePackages>,
        staging_root: &Path,
        limits: SolveLimits,
        processor_time: Option<Duration>,
        cancellation: &CancellationToken,
    ) -> Result<SolidMeshes, SolveError> {
        let started = Instant::now();
        self.discover_gmsh(cancellation)?;
        let staging = Staging::new(staging_root, MESH_STAGING_PREFIX)?;
        let input = staging.input();
        for (index, solid) in jobs.iter().enumerate() {
            let folder = input.join(index.to_string());
            fs::create_dir(&folder)?;
            solid.job.write(&folder)?;
            fs::write(folder.join("skin.npz"), &solid.skin)?;
        }
        fs::write(input.join("solids.py"), PROGRAMS.join("\n"))?;
        let digest = envelope_mesher
            .and_then(|packages| packages.files.get(PROGRAM))
            .map_or("none", String::as_str);
        let (time, clock) = match processor_time {
            Some(time) => (time, "processor"),
            None => (limits.wall_time.saturating_sub(started.elapsed()), "wall"),
        };
        let seconds = time.saturating_sub(START_AND_READING).as_secs_f64();
        let run = self.run_container(
            &ContainerJob {
                image: GMSH_IMAGE,
                version: GMSH_VERSION,
                platform: native_platform(),
                script: &format!(
                    "exec 2>&1\nTIMEFORMAT=\"isogaze_compute_seconds %R\"\ntime python3 -I -B /input/solids.py {} {seconds:.3} {digest} {clock}\n",
                    jobs.len()
                ),
                staging: &staging,
                runtime: None,
                packages: envelope_mesher.map(|packages| packages.library.as_path()),
                started,
                limits,
            },
            cancellation,
            |_| None::<()>,
            |()| {},
        )?;
        if run.exit_code != 0 {
            return Err(run.failure(limits));
        }
        let logs = run.log.split("\nisogaze_solid ").skip(1);
        let meshes = jobs
            .iter()
            .zip(logs)
            .enumerate()
            .map(|(index, (solid, log))| {
                let path = staging.work().join(format!("{index}/mesh.msh"));
                if !log.lines().any(finished) {
                    return Err(why_not(log, limits));
                }
                let raw = read_bounded(&path, DISK_BYTES)?;
                let text = std::str::from_utf8(&raw).map_err(|_| {
                    SolveError::Failed("the mesher returned a non-text mesh".into())
                })?;
                let job = &solid.job;
                let mesh = msh::read(
                    text,
                    job.request.element(),
                    &job.boundary_names,
                    &job.volume_names,
                )?;
                let quality = MeshQuality::of(job.request.solver, &mesh)?;
                Ok(SolidMesh {
                    mesh,
                    quality,
                    log: log.into(),
                })
            })
            .collect::<Vec<_>>();
        if meshes.len() != jobs.len() {
            return Err(SolveError::Failed(
                "the mesher skipped a solid of the file".into(),
            ));
        }
        Ok(SolidMeshes {
            meshes,
            compute_wall_ms: run.compute_wall_ms()? as u64,
            container_peak_bytes: run.container_peak_bytes,
            container_cpu: run.container_cpu,
            log: run.log,
        })
    }
}

fn finished(line: &str) -> bool {
    line.strip_prefix("isogaze_route ")
        .is_some_and(|route| route.ends_with(" 0"))
}

fn why_not(log: &str, limits: SolveLimits) -> SolveError {
    let last = log
        .lines()
        .rfind(|line| line.starts_with("*ERROR ") || line.starts_with("isogaze_route "));
    let reasons = log
        .lines()
        .filter_map(|line| line.strip_prefix("*ERROR "))
        .collect::<Vec<_>>();
    if last.is_some_and(|line| line.ends_with(" None") || line.contains("no time was left")) {
        return limits.exceeded();
    }
    SolveError::InvalidMesh(if reasons.is_empty() {
        "the mesher stopped without a reason".into()
    } else {
        reasons.join("; ")
    })
}
