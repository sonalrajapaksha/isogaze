use crate::sketch::Sketch;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, path::Path};

#[derive(schemars::JsonSchema, Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub source: String,
    pub parameters: BTreeMap<String, Parameter>,
    pub features: BTreeMap<String, String>,
    pub regions: Vec<String>,
    pub sketch: Option<Sketch>,
}

#[derive(schemars::JsonSchema, Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub unit: String,
    pub min: f64,
    pub max: f64,
    pub value: f64,
}

#[derive(Debug, Deserialize, Serialize)]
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
    if iteration.reason.trim().is_empty()
        || iteration.part.parameters.values().any(|p| {
            p.unit.is_empty()
                || !p.min.is_finite()
                || !p.max.is_finite()
                || !(p.min..=p.max).contains(&p.value)
        })
    {
        return Err(io::Error::other(
            "Give a reason and finite parameter values within their declared ranges.",
        ));
    }
    let mut remaining = milliseconds
        .checked_sub(iteration.solve_ms)
        .ok_or_else(|| io::Error::other("Solve budget exhausted"))?;
    for index in 0..limit {
        let path = directory.join(format!("{index}.json"));
        match std::fs::read(&path) {
            Ok(bytes) => {
                let previous: Iteration = serde_json::from_slice(&bytes)?;
                remaining = remaining
                    .checked_sub(previous.solve_ms)
                    .ok_or_else(|| io::Error::other("Solve budget exhausted"))?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut file = tempfile::NamedTempFile::new_in(directory)?;
                serde_json::to_writer(&mut file, &iteration)?;
                file.as_file().sync_all()?;
                file.persist_noclobber(path)?;
                return Ok(index);
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("Iteration budget exhausted"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_preserves_history_and_budgets() {
        let directory = tempfile::tempdir().unwrap();
        let append = |solve_ms| {
            record(
                directory.path(),
                Iteration {
                    part: Part::default(),
                    reason: "Reduce weight".into(),
                    result: serde_json::json!({"error":"missing solid"}),
                    solve_ms,
                },
                2,
                10,
            )
        };
        assert_eq!(append(6).unwrap(), 0);
        assert!(append(5).is_err());
        assert_eq!(append(4).unwrap(), 1);
        assert!(append(0).is_err());
        for key in ["load", "limit", "design"] {
            assert!(serde_json::from_value::<Part>(serde_json::json!({(key): 1})).is_err());
        }
    }
}
