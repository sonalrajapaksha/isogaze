use crate::{
    SolveError, SolveLimits, Solver,
    checkpoint_calculix::{self as ccx, StepResults},
    docker::Staging,
    pressure_samples::{self, PressureSamples},
    publish_directory,
    stage_store::tree_sha256,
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
const FIELDS: [&str; 4] = ["U", "p", "phi", "uniform/time"];
const SAMPLES: &str = "postProcessing";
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
    pub completed: u32,
    pub unit: CheckpointUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointUnit {
    Iteration,
    AnalysisStep,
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
    solver: Solver,
    end: u32,
    sampled: Vec<String>,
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
        let configuration = match solver {
            Solver::Elmer | Solver::CodeAster => {
                return Err(SolveError::Unsupported(
                    "This solver’s checkpoint and resume are unavailable".into(),
                ));
            }
            Solver::OpenFoam => read_control_dict(&input)?,
            Solver::Calculix => ccx::deck(&input, limits.disk_bytes.get())?,
        };
        let end = match solver {
            Solver::Elmer | Solver::CodeAster => {
                unreachable!("stored solver continuation was refused")
            }
            Solver::OpenFoam => foam_end(&configuration)?,
            Solver::Calculix => ccx::resume_points(&configuration)?,
        };
        let mut checkpoint = Self {
            options,
            input_sha256: sha256_bytes(format!("{}\n{script}", tree_sha256(&input)?).as_bytes()),
            run_id: staging.name().to_owned(),
            platform,
            solver,
            end,
            sampled: if solver == Solver::OpenFoam {
                pressure_samples::sampled(&configuration)
            } else {
                Vec::new()
            },
            resumed: None,
        };
        if let Some(source) = options.resume {
            checkpoint.load(source, &work, limits.disk_bytes.get())?;
        }
        match solver {
            Solver::Elmer | Solver::CodeAster => {
                unreachable!("stored solver continuation was refused")
            }
            Solver::OpenFoam => checkpoint.configure_foam(&input, configuration)?,
            Solver::Calculix => ccx::write(
                &configuration,
                &input,
                checkpoint
                    .resumed
                    .as_ref()
                    .map_or(0, |run| run.from.completed),
                options.save.is_some(),
            )?,
        }
        Ok(Some(checkpoint))
    }

    fn configure_foam(&self, input: &Path, mut text: String) -> Result<(), SolveError> {
        if self.options.resume.is_some() {
            text = text.replace("startFrom startTime;", "startFrom latestTime;");
        }
        if self.options.save.is_some() {
            let end = self.end;
            let interval = (1..=(end / 20).max(1))
                .rev()
                .find(|n| end.is_multiple_of(*n))
                .unwrap_or(1);
            text = text.replace(
                &format!("writeInterval {end};"),
                &format!("writeInterval {interval};\npurgeWrite 2;"),
            );
        }
        fs::write(input.join("system/controlDict"), text)?;
        Ok(())
    }

    fn samples_at(&self, iteration: u32) -> &[String] {
        if iteration < pressure_samples::first_iteration(self.end) {
            &[]
        } else {
            &self.sampled
        }
    }

    fn unit(&self) -> CheckpointUnit {
        match self.solver {
            Solver::Elmer | Solver::CodeAster => {
                unreachable!("stored solver continuation was refused")
            }
            Solver::OpenFoam => CheckpointUnit::Iteration,
            Solver::Calculix => CheckpointUnit::AnalysisStep,
        }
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

    pub(crate) fn complete(&self, work: &Path, disk_bytes: u64) -> Result<(), SolveError> {
        if self.solver == Solver::Calculix && self.resumed.is_some() {
            return StepResults::of_run(work, self.end, disk_bytes)?.save(work);
        }
        if self.solver == Solver::OpenFoam
            && !work
                .join(self.end.to_string())
                .symlink_metadata()
                .is_ok_and(|entry| entry.is_dir())
        {
            return Err(SolveError::Failed(format!(
                "OpenFOAM did not write its planned final iteration {}",
                self.end
            )));
        }
        Ok(())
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
        let iteration = manifest.part.completed;
        if manifest.version != 2
            || manifest.image != self.solver.image()
            || manifest.platform != self.platform
            || manifest.input_sha256 != self.input_sha256
            || !(1..self.end).contains(&iteration)
            || manifest.part.unit != self.unit()
        {
            return Err(invalid(
                "the checkpoint does not match this case, engine, or platform",
            ));
        }
        match self.solver {
            Solver::Elmer | Solver::CodeAster => {
                unreachable!("stored solver continuation was refused")
            }
            Solver::OpenFoam => {
                let fields = source.join(iteration.to_string());
                if !fields.symlink_metadata()?.is_dir() {
                    return Err(invalid("the checkpoint field path must be a directory"));
                }
                let samples = self.samples_at(iteration);
                if manifest.fields.contains_key(SAMPLES) == samples.is_empty()
                    || manifest.fields.len() != FIELDS.len() + usize::from(!samples.is_empty())
                {
                    return Err(invalid(
                        "the checkpoint does not hold the fields and pressure samples that this case needs. Save a new one",
                    ));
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
                for name in samples {
                    let file = pressure_samples::stored(name);
                    let bytes = read_regular(&source.join(&file), remaining)?
                        .ok_or_else(|| invalid("the checkpoint pressure samples are missing"))?;
                    remaining -= bytes.len() as u64;
                    fs::create_dir_all(work.join(&file).parent().unwrap())?;
                    fs::write(work.join(file), bytes)?;
                }
                if !samples.is_empty()
                    && manifest.fields.get(SAMPLES) != Some(&samples_sha256(work, samples)?)
                {
                    return Err(invalid(
                        "the checkpoint pressure samples failed their integrity check",
                    ));
                }
            }
            Solver::Calculix => {
                let restart = work.join(ccx::RESUME);
                remaining -= ccx::copy(&source.join(ccx::RESTART), &restart, remaining, iteration)?;
                StepResults::restore(source, work, iteration, remaining)?;
                let earlier = StepResults::earlier_folder(work);
                for (name, copied) in [
                    (ccx::RESTART, restart),
                    (ccx::FIELDS, earlier.join(ccx::FIELDS)),
                    (ccx::STATUS, earlier.join(ccx::STATUS)),
                ] {
                    if manifest.fields.get(name) != Some(&sha256_file(&copied)?) {
                        return Err(invalid(
                            "the CalculiX restart data failed its integrity check",
                        ));
                    }
                }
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
        let minimum = self.resumed.as_ref().map_or(0, |run| run.from.completed);
        if self.solver == Solver::Calculix {
            let source = work.join(ccx::RESTART);
            let (step, _) = ccx::open(&source)?;
            if step <= minimum || step >= self.end {
                return Err(invalid(
                    "no additional intermediate CalculiX step completed",
                ));
            }
            return publish_directory(target, |stage| {
                let bytes = ccx::copy(&source, &stage.join(ccx::RESTART), disk_bytes, step)?;
                let remaining = disk_bytes - bytes;
                let results = StepResults::of_run(work, step, disk_bytes)?;
                results.require_steps(step)?;
                let remaining = remaining
                    .checked_sub(results.bytes())
                    .ok_or_else(|| SolveError::Budget("checkpoint bytes".into()))?;
                results.save(stage)?;
                let digests = [ccx::RESTART, ccx::FIELDS, ccx::STATUS]
                    .into_iter()
                    .map(|name| Ok((name.into(), sha256_file(stage.join(name))?)))
                    .collect::<Result<_, SolveError>>()?;
                self.write_manifest(stage, digests, step, wall_ms, remaining)
            });
        }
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
            let first = pressure_samples::first_iteration(self.end);
            let samples = self
                .samples_at(iteration)
                .iter()
                .map(|name| {
                    PressureSamples::read(work, name, disk_bytes)
                        .ok()?
                        .up_to(first, iteration)
                        .map(|samples| (name, samples))
                })
                .collect::<Option<Vec<_>>>();
            let Some(samples) = samples else {
                continue;
            };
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
                for (name, samples) in &samples {
                    remaining = remaining
                        .checked_sub(samples.save(&stage.join(pressure_samples::stored(name)))?)
                        .ok_or_else(|| SolveError::Budget("checkpoint bytes".into()))?;
                }
                if !samples.is_empty() {
                    let digest = samples_sha256(stage, self.samples_at(iteration))?;
                    digests.insert(SAMPLES.into(), digest);
                }
                self.write_manifest(stage, digests, iteration, wall_ms, remaining)
            });
        }
        Err(invalid("no complete intermediate iteration is available"))
    }

    fn write_manifest(
        &self,
        stage: &Path,
        fields: BTreeMap<String, String>,
        completed: u32,
        wall_ms: u64,
        remaining: u64,
    ) -> Result<(), SolveError> {
        let manifest = Manifest {
            version: 2,
            input_sha256: self.input_sha256.clone(),
            image: self.solver.image().into(),
            platform: self.platform.into(),
            part: CheckpointPart {
                run_id: self.run_id.clone(),
                wall_ms,
                completed,
                unit: self.unit(),
            },
            fields,
        };
        let bytes = serde_json::to_vec(&manifest).map_err(|error| invalid(&error.to_string()))?;
        if bytes.len() as u64 > remaining {
            return Err(SolveError::Budget("checkpoint bytes".into()));
        }
        isogaze_core::sidecar::write_atomic(&stage.join(MANIFEST), &bytes)?;
        Ok(())
    }
}

fn samples_sha256(folder: &Path, names: &[String]) -> Result<String, SolveError> {
    let files = names
        .iter()
        .map(|name| {
            let digest = sha256_file(folder.join(pressure_samples::stored(name)))?;
            Ok(format!("{name} {digest}\n"))
        })
        .collect::<Result<String, SolveError>>()?;
    Ok(sha256_bytes(files.as_bytes()))
}

fn read_control_dict(input: &Path) -> Result<String, SolveError> {
    String::from_utf8(
        read_regular(&input.join("system/controlDict"), 1024 * 1024)?.ok_or_else(|| {
            SolveError::Unsupported("checkpointing needs the simpleFoam control dictionary".into())
        })?,
    )
    .map_err(|_| invalid("the control dictionary is not UTF-8"))
}

fn foam_end(control: &str) -> Result<u32, SolveError> {
    control
        .lines()
        .find_map(|line| {
            line.strip_prefix("endTime ")?
                .strip_suffix(';')?
                .parse::<u32>()
                .ok()
        })
        .filter(|end| *end >= 2 && control.contains("application simpleFoam;"))
        .ok_or_else(|| invalid("this solve has no intermediate simpleFoam iteration"))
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
    if !source.parent().unwrap().symlink_metadata()?.is_dir() {
        return Err(invalid(
            "checkpoint field directories must be regular directories",
        ));
    }
    fs::create_dir_all(destination.parent().unwrap())?;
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
