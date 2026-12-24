use crate::{
    SolveError, SolveLimits, Solver, docker::Staging, publish_directory, stage_store::tree_sha256,
};
use isogaze_core::{
    project::{sha256_bytes, sha256_file},
    sidecar::{open_regular, read_regular},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

const MANIFEST: &str = "checkpoint.json";
const FIELDS: [&str; 3] = ["U", "p", "phi"];
const FOOTER: &[u8] =
    b"// ************************************************************************* //";

#[derive(Debug, Clone, Copy, Default)]
pub struct Continuation<'a> {
    pub save: Option<&'a Path>,
    pub resume: Option<&'a Path>,
}

impl Continuation<'_> {
    pub fn active(self) -> bool {
        self.save.is_some() || self.resume.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointPart {
    pub run_id: String,
    pub wall_ms: u64,
    pub completed_iteration: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinuedRun {
    pub from: CheckpointPart,
    pub run_id: String,
    pub checkpoint_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    input_sha256: String,
    image: String,
    platform: String,
    part: CheckpointPart,
    fields: BTreeMap<String, String>,
}

pub(crate) struct Checkpoint<'a> {
    options: Continuation<'a>,
    input_sha256: String,
    run_id: String,
    platform: &'a str,
    end: u32,
    resumed: Option<ContinuedRun>,
}

impl<'a> Checkpoint<'a> {
    pub(crate) fn prepare(
        options: Continuation<'a>,
        solver: Solver,
        platform: &'a str,
        staging: &Staging,
        limits: SolveLimits,
        script: &str,
    ) -> Result<Option<Self>, SolveError> {
        if !options.active() {
            return Ok(None);
        }
        if solver != Solver::OpenFoam {
            return Err(SolveError::Unsupported(
                "this CalculiX case has no connector checkpoint between analysis steps".into(),
            ));
        }
        if let Some(path) = options.save
            && path.symlink_metadata().is_ok()
        {
            return Err(SolveError::InvalidCase(format!(
                "checkpoint destination {} already exists",
                path.display()
            )));
        }
        let input = staging.input();
        let work = staging.work();
        let control_dict = input.join("system/controlDict");
        let control =
            String::from_utf8(read_regular(&control_dict, 1024 * 1024)?.ok_or_else(|| {
                SolveError::Unsupported(
                    "checkpointing needs the simpleFoam control dictionary".into(),
                )
            })?)
            .map_err(|_| invalid("the control dictionary is not UTF-8"))?;
        let end = control
            .lines()
            .find_map(|line| {
                line.strip_prefix("endTime ")?
                    .strip_suffix(';')?
                    .parse::<u32>()
                    .ok()
            })
            .filter(|end| *end >= 2 && control.contains("application simpleFoam;"))
            .ok_or_else(|| invalid("this solve has no intermediate simpleFoam iteration"))?;
        let mut checkpoint = Self {
            options,
            input_sha256: sha256_bytes(format!("{}\n{script}", tree_sha256(&input)?).as_bytes()),
            run_id: staging.name().to_owned(),
            platform,
            end,
            resumed: None,
        };
        if let Some(source) = options.resume {
            checkpoint.load(source, &work, limits.disk_bytes.get())?;
        }
        let mut updated = control;
        if options.resume.is_some() {
            updated = updated.replace("startFrom startTime;", "startFrom latestTime;");
        }
        if options.save.is_some() {
            let interval = (1..=(end / 20).max(1))
                .rev()
                .find(|n| end.is_multiple_of(*n))
                .unwrap_or(1);
            updated = updated.replace(
                &format!("writeInterval {end};"),
                &format!("writeInterval {interval};\npurgeWrite 2;"),
            );
        }
        fs::write(control_dict, updated)?;
        Ok(Some(checkpoint))
    }

    pub(crate) fn interruption(
        &self,
        error: SolveError,
        work: &Path,
        wall_ms: u64,
        disk_bytes: u64,
    ) -> SolveError {
        let Some(target) = self.options.save else {
            return error;
        };
        let detail = match self.save(target, work, wall_ms, disk_bytes) {
            Ok(()) => format!("saved checkpoint to {}", target.display()),
            Err(reason) => format!("no checkpoint saved ({reason})"),
        };
        SolveError::Interrupted {
            cause: Box::new(error),
            detail,
        }
    }

    pub(crate) fn continued_run(self) -> Option<ContinuedRun> {
        self.resumed
    }

    fn load(&mut self, source: &Path, work: &Path, mut remaining: u64) -> Result<(), SolveError> {
        if !source.symlink_metadata()?.is_dir() {
            return Err(invalid("the checkpoint path must be a directory"));
        }
        let raw = read_regular(&source.join(MANIFEST), 8192)?
            .ok_or_else(|| invalid("the checkpoint manifest is missing"))?;
        let manifest: Manifest = serde_json::from_slice(&raw).map_err(|error| {
            invalid(&format!("the checkpoint manifest is unreadable ({error})"))
        })?;
        let iteration = manifest.part.completed_iteration;
        if manifest.version != 1
            || manifest.image != Solver::OpenFoam.image()
            || manifest.platform != self.platform
            || manifest.input_sha256 != self.input_sha256
            || !(1..self.end).contains(&iteration)
            || manifest.fields.len() != FIELDS.len()
        {
            return Err(invalid(
                "the checkpoint does not match this case, engine, or platform",
            ));
        }
        let fields = source.join(iteration.to_string());
        if !fields.symlink_metadata()?.is_dir() {
            return Err(invalid("the checkpoint field path must be a directory"));
        }
        let destination = work.join(iteration.to_string());
        fs::create_dir(&destination)?;
        for field in FIELDS {
            let to = destination.join(field);
            copy_field(&fields.join(field), &to, &mut remaining)?;
            if manifest.fields.get(field) != Some(&sha256_file(&to)?) {
                return Err(invalid("a checkpoint field failed its integrity check"));
            }
        }
        self.resumed = Some(ContinuedRun {
            from: manifest.part,
            run_id: self.run_id.clone(),
            checkpoint_sha256: sha256_bytes(&raw),
        });
        Ok(())
    }

    fn save(
        &self,
        target: &Path,
        work: &Path,
        wall_ms: u64,
        disk_bytes: u64,
    ) -> Result<(), SolveError> {
        let minimum = self
            .resumed
            .as_ref()
            .map_or(0, |run| run.from.completed_iteration);
        let mut candidates = fs::read_dir(work)?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| {
                let name = entry.file_name();
                let name = name.to_str()?;
                let iteration = name.parse::<u32>().ok()?;
                (iteration > minimum && iteration < self.end && iteration.to_string() == name)
                    .then_some((iteration, entry.path()))
            })
            .collect::<Vec<_>>();
        candidates.sort_unstable_by_key(|(iteration, _)| std::cmp::Reverse(*iteration));
        for (iteration, from) in candidates {
            if !FIELDS
                .iter()
                .all(|field| complete_field(&from.join(field)).is_ok())
            {
                continue;
            }
            return publish_directory(target, |stage| {
                let fields = stage.join(iteration.to_string());
                fs::create_dir(&fields)?;
                let mut remaining = disk_bytes;
                let mut digests = BTreeMap::new();
                for field in FIELDS {
                    let path = fields.join(field);
                    copy_field(&from.join(field), &path, &mut remaining)?;
                    digests.insert(field.into(), sha256_file(&path)?);
                }
                let manifest = Manifest {
                    version: 1,
                    input_sha256: self.input_sha256.clone(),
                    image: Solver::OpenFoam.image().into(),
                    platform: self.platform.into(),
                    part: CheckpointPart {
                        run_id: self.run_id.clone(),
                        wall_ms,
                        completed_iteration: iteration,
                    },
                    fields: digests,
                };
                let bytes =
                    serde_json::to_vec(&manifest).map_err(|error| invalid(&error.to_string()))?;
                if bytes.len() as u64 > remaining {
                    return Err(SolveError::Budget("checkpoint bytes".into()));
                }
                fs::write(stage.join(MANIFEST), bytes)?;
                Ok(())
            });
        }
        Err(invalid("no complete intermediate iteration is available"))
    }
}

fn complete_field(path: &Path) -> io::Result<File> {
    let mut file = open_regular(OpenOptions::new().read(true), path)?;
    let size = file.metadata()?.len();
    let tail_size = size.min(128);
    file.seek(SeekFrom::End(-(tail_size as i64)))?;
    let mut tail = [0; 128];
    file.read_exact(&mut tail[..tail_size as usize])?;
    if !tail.windows(FOOTER.len()).any(|window| window == FOOTER) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete OpenFOAM field",
        ));
    }
    file.rewind()?;
    Ok(file)
}

fn copy_field(source: &Path, destination: &Path, remaining: &mut u64) -> Result<(), SolveError> {
    let mut input = complete_field(source)?.take(remaining.saturating_add(1));
    let mut output = File::create_new(destination)?;
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut total = 0_u64;
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        if buffer[..count]
            .iter()
            .any(|byte| matches!(byte, b'#' | b'$' | 0))
        {
            return Err(invalid("checkpoint fields must be plain OpenFOAM data"));
        }
        use std::io::Write;
        output.write_all(&buffer[..count])?;
        total += count as u64;
        if total > *remaining {
            return Err(SolveError::Budget("checkpoint bytes".into()));
        }
    }
    *remaining -= total;
    output.sync_all()?;
    Ok(())
}

fn invalid(reason: &str) -> SolveError {
    SolveError::InvalidCase(reason.into())
}
