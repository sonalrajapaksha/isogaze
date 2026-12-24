use super::Part;
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Iteration {
    pub part: Part,
    pub reason: String,
    pub result: serde_json::Value,
    pub solve_ms: u64,
}

pub fn record(
    directory: &Path,
    iteration: Iteration,
    limit: usize,
    milliseconds: u64,
) -> io::Result<usize> {
    if iteration.reason.trim().is_empty() {
        return Err(io::Error::other("Give a reason for the change."));
    }
    let earlier = read_all(directory)?;
    if earlier.len() >= limit {
        return Err(io::Error::other(format!(
            "The iteration budget of {limit} is used up."
        )));
    }
    let used: u64 = earlier.iter().map(|iteration| iteration.solve_ms).sum();
    if iteration.solve_ms > 0 && used > milliseconds {
        return Err(io::Error::other("The solve budget is used up."));
    }
    let index = earlier.len();
    let path = directory.join(format!("{index}.json"));
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(&mut file, &iteration)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(index)
}

pub(super) fn read_all(directory: &Path) -> io::Result<Vec<Iteration>> {
    let mut found = Vec::new();
    loop {
        match std::fs::read(directory.join(format!("{}.json", found.len()))) {
            Ok(bytes) => found.push(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(found),
            Err(error) => return Err(error),
        }
    }
}
