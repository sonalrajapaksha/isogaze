use crate::SolveError;
use isogaze_core::sidecar::{open_regular, read_regular, write_atomic};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

pub(crate) const DECK: &str = "beam.inp";
pub(crate) const RESTART: &str = "beam.rout";
pub(crate) const RESUME: &str = "beam.rin";
pub(crate) const FIELDS: &str = "beam.frd";
pub(crate) const STATUS: &str = "beam.sta";
const EARLIER: &str = "earlier";
const FIELD_HEADER: &str = "1PSTEP";

pub(crate) fn deck(input: &Path, budget: u64) -> Result<String, SolveError> {
    String::from_utf8(read_regular(&input.join(DECK), budget)?.ok_or_else(|| {
        SolveError::Unsupported(
            "this CalculiX connector does not write an independent beam.inp deck".into(),
        )
    })?)
    .map_err(|_| SolveError::InvalidCase("the generated CalculiX deck is not UTF-8".into()))
}

pub(crate) fn resume_points(deck: &str) -> Result<u32, SolveError> {
    let steps = deck
        .lines()
        .filter(|line| card(line) == Some("*STEP"))
        .count();
    let ends = deck
        .lines()
        .filter(|line| card(line) == Some("*END STEP"))
        .count();
    if steps < 2 || steps != ends || deck.lines().any(|line| card(line) == Some("*RESTART")) {
        return Err(SolveError::Unsupported(
            "CalculiX continuation needs at least two independent analysis steps in the generated deck".into(),
        ));
    }
    let is_static = |line: &&str| card(line) == Some("*STATIC");
    if deck.lines().filter(is_static).count() != steps {
        return Err(SolveError::Unsupported(
            "CalculiX continuation of steps other than static ones. They need files of the earlier steps that a checkpoint does not hold".into(),
        ));
    }
    u32::try_from(steps)
        .map_err(|_| SolveError::Unsupported("too many CalculiX steps to checkpoint".into()))
}

pub(crate) fn write(
    deck: &str,
    input: &Path,
    resume_from: u32,
    save: bool,
) -> Result<(), SolveError> {
    let mut updated = if resume_from == 0 {
        String::new()
    } else {
        format!("*RESTART,READ,STEP={resume_from}\n")
    };
    let mut step = 0;
    for line in deck.lines() {
        if card(line) == Some("*STEP") {
            step += 1;
        }
        if resume_from > 0 && step <= resume_from {
            continue;
        }
        if save && card(line) == Some("*END STEP") {
            updated.push_str("*RESTART,WRITE,FREQUENCY=1,OVERLAY\n");
        }
        updated.push_str(line);
        updated.push('\n');
    }
    fs::write(input.join(DECK), updated)?;
    Ok(())
}

pub(crate) fn open(path: &Path) -> Result<(u32, File), SolveError> {
    let mut file = open_regular(OpenOptions::new().read(true), path)?;
    let mut header = [0; 100];
    file.read_exact(&mut header)?;
    let number = |index| u32::from_le_bytes(header[index..index + 4].try_into().unwrap());
    if number(0) != 80
        || !header[4..84].starts_with(b"Version 2.23 ")
        || number(84) != 80
        || number(88) != 4
        || number(96) != 4
        || number(92) == 0
    {
        return Err(SolveError::InvalidCase(
            "the CalculiX restart header is incomplete or has an unexpected version".into(),
        ));
    }
    use std::io::Seek;
    file.rewind()?;
    Ok((number(92), file))
}

pub(crate) fn copy(
    source: &Path,
    destination: &Path,
    limit: u64,
    step: u32,
) -> Result<u64, SolveError> {
    let (actual, input) = open(source)?;
    if actual != step {
        return Err(SolveError::InvalidCase(
            "the CalculiX restart step does not match the checkpoint manifest".into(),
        ));
    }
    let mut destination = File::create_new(destination)?;
    let bytes = io::copy(&mut input.take(limit.saturating_add(1)), &mut destination)?;
    if bytes > limit {
        return Err(SolveError::Budget("CalculiX restart bytes".into()));
    }
    destination.sync_all()?;
    Ok(bytes)
}

pub(crate) struct StepResults {
    fields: String,
    status: String,
}

impl StepResults {
    fn read(fields: &Path, status: &Path, limit: u64) -> Result<Self, SolveError> {
        let text = |path: &Path, limit| {
            let bytes = read_regular(path, limit)?.ok_or_else(|| {
                SolveError::InvalidCase(
                    "the CalculiX results of the earlier steps are missing".into(),
                )
            })?;
            String::from_utf8(bytes)
                .map_err(|_| SolveError::InvalidCase("the CalculiX results are not UTF-8".into()))
        };
        let fields = text(fields, limit)?;
        let status = text(status, limit - fields.len() as u64)?;
        Ok(Self { fields, status })
    }

    pub(crate) fn of_run(work: &Path, last: u32, limit: u64) -> Result<Self, SolveError> {
        let found = Self::read(&work.join(FIELDS), &work.join(STATUS), limit)?;
        let earlier = [FIELDS, STATUS].map(|name| work.join(EARLIER).join(name));
        let whole = if earlier[0].is_file() {
            let left = limit - (found.fields.len() + found.status.len()) as u64;
            Self::read(&earlier[0], &earlier[1], left)?.followed_by(&found)
        } else {
            found
        };
        Ok(whole.up_to(last))
    }

    pub(crate) fn restore(
        source: &Path,
        work: &Path,
        last: u32,
        limit: u64,
    ) -> Result<(), SolveError> {
        let earlier = Self::read(&source.join(FIELDS), &source.join(STATUS), limit)?;
        earlier.require_steps(last)?;
        let folder = work.join(EARLIER);
        fs::create_dir(&folder)?;
        earlier.save(&folder)
    }

    pub(crate) fn earlier_folder(work: &Path) -> PathBuf {
        work.join(EARLIER)
    }

    pub(crate) fn bytes(&self) -> u64 {
        (self.fields.len() + self.status.len()) as u64
    }

    pub(crate) fn save(&self, folder: &Path) -> Result<(), SolveError> {
        write_atomic(&folder.join(FIELDS), self.fields.as_bytes())?;
        write_atomic(&folder.join(STATUS), self.status.as_bytes())?;
        Ok(())
    }

    fn followed_by(mut self, later: &Self) -> Self {
        let start = field_steps(&later.fields)
            .next()
            .map_or(later.fields.len(), |(start, _)| start);
        self.fields.push_str(&later.fields[start..]);
        self.status.push_str(&later.status);
        self
    }

    fn up_to(mut self, last: u32) -> Self {
        let end = field_steps(&self.fields)
            .find(|&(_, step)| step > last)
            .map(|(start, _)| start);
        if let Some(end) = end {
            self.fields.truncate(end);
        }
        self.status = self
            .status
            .split_inclusive('\n')
            .filter(|line| status_step(line).is_none_or(|step| step <= last))
            .collect();
        self
    }

    pub(crate) fn require_steps(&self, last: u32) -> Result<(), SolveError> {
        let steps: BTreeSet<_> = field_steps(&self.fields).map(|(_, step)| step).collect();
        let counted: BTreeSet<_> = self.status.lines().filter_map(status_step).collect();
        if [steps, counted]
            .iter()
            .any(|found| !found.iter().copied().eq(1..=last))
        {
            return Err(SolveError::InvalidCase(format!(
                "the CalculiX results do not hold each of the steps 1 to {last}"
            )));
        }
        Ok(())
    }
}

fn field_steps(fields: &str) -> impl Iterator<Item = (usize, u32)> {
    let mut start = 0;
    fields.split_inclusive('\n').filter_map(move |line| {
        let at = start;
        start += line.len();
        let step = line.trim_start().strip_prefix(FIELD_HEADER)?;
        Some((at, step.split_whitespace().nth(2)?.parse().ok()?))
    })
}

fn status_step(line: &str) -> Option<u32> {
    line.split_whitespace().next()?.parse().ok()
}

fn card(line: &str) -> Option<&str> {
    line.trim().split(',').next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuation_reuses_only_steps_after_the_saved_state() {
        let case = "*NODE\n1,0,0,0\n*STEP\n*STATIC\n*END STEP\n*STEP,NLGEOM\n*STATIC\n*END STEP\n";
        assert_eq!(resume_points(case).unwrap(), 2);
        let folder = tempfile::tempdir().unwrap();
        write(case, folder.path(), 1, true).unwrap();
        assert_eq!(
            fs::read_to_string(folder.path().join(DECK)).unwrap(),
            "*RESTART,READ,STEP=1\n*STEP,NLGEOM\n*STATIC\n*RESTART,WRITE,FREQUENCY=1,OVERLAY\n*END STEP\n"
        );
    }

    #[test]
    fn a_step_that_needs_the_files_of_an_earlier_one_cannot_be_continued() {
        let deck = "*STEP\n*FREQUENCY,STORAGE=YES\n*END STEP\n*STEP\n*STEADY STATE DYNAMICS\n*END STEP\n*STEP\n*STATIC\n*END STEP\n";
        let error = resume_points(deck).unwrap_err().to_string();
        assert!(error.contains("other than static"), "{error}");
    }

    fn results(steps: &[u32], end: &str) -> StepResults {
        let block = |step: &u32| format!("    1PSTEP  7  4  {step}\n  100CL {step}\n -3\n");
        let row = |step: &u32| format!("  {step}  1  1  2\n");
        StepResults {
            fields: format!(
                "    1C\n{}{end}",
                steps.iter().map(block).collect::<String>()
            ),
            status: format!("STEP INC\n{}", steps.iter().map(row).collect::<String>()),
        }
    }

    #[test]
    fn the_results_of_a_continued_run_follow_the_earlier_ones() {
        let earlier = results(&[1, 1, 2, 2, 3], " 9999\n").up_to(2);
        earlier.require_steps(2).unwrap();
        assert!(earlier.require_steps(3).is_err());
        let whole = earlier.followed_by(&results(&[3, 4], " 9999\n"));
        whole.require_steps(4).unwrap();
        assert_eq!(whole.fields, results(&[1, 1, 2, 2, 3, 4], " 9999\n").fields);
        assert!(results(&[3, 4], "").require_steps(4).is_err());
    }
}
