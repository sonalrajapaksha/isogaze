use crate::SolveError;
use isogaze_core::sidecar::{open_regular, read_regular};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::Path,
};

pub(crate) const DECK: &str = "beam.inp";
pub(crate) const RESTART: &str = "beam.rout";
pub(crate) const RESUME: &str = "beam.rin";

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
}
