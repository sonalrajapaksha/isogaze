use crate::SolveError;
use isogaze_core::sidecar::{read_regular, write_atomic};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const FILE: &str = "surfaceFieldValue.dat";

pub(crate) fn first_iteration(iterations: u32) -> u32 {
    iterations - iterations / 4
}

pub(crate) fn sampled(control: &str) -> Vec<String> {
    control
        .lines()
        .filter_map(|line| line.trim().strip_suffix(" {"))
        .filter(|name| name.ends_with("_p"))
        .map(Into::into)
        .collect()
}

pub(crate) fn stored(name: &str) -> PathBuf {
    folder(name).join("0").join(FILE)
}

fn folder(name: &str) -> PathBuf {
    Path::new("postProcessing").join(name)
}

#[derive(Default)]
pub(crate) struct PressureSamples {
    header: String,
    rows: BTreeMap<u32, String>,
}

impl PressureSamples {
    pub(crate) fn read(work: &Path, name: &str, limit: u64) -> Result<Self, SolveError> {
        let mut starts = fs::read_dir(work.join(folder(name)))?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let start = entry.file_name().to_str()?.parse::<u32>().ok()?;
                Some((start, entry.path().join(FILE)))
            })
            .collect::<Vec<_>>();
        starts.sort_unstable();
        let mut found = Self::default();
        for (_, path) in starts {
            let text = read_regular(&path, limit)?
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .ok_or_else(|| {
                    SolveError::Failed(format!("the pressure samples of {name} are unreadable"))
                })?;
            found.append(&text);
        }
        Ok(found)
    }

    fn append(&mut self, text: &str) {
        if self.header.is_empty() {
            self.header = text
                .split_inclusive('\n')
                .take_while(|line| line.starts_with('#'))
                .collect();
        }
        self.rows.extend(text.lines().filter_map(|line| {
            let iteration = line.split_whitespace().next()?.parse().ok()?;
            Some((iteration, line.to_owned()))
        }));
    }

    pub(crate) fn values(&self) -> BTreeMap<u32, f64> {
        self.rows
            .iter()
            .filter_map(|(&iteration, line)| {
                Some((iteration, line.split_whitespace().nth(1)?.parse().ok()?))
            })
            .collect()
    }

    pub(crate) fn up_to(mut self, first: u32, last: u32) -> Option<Self> {
        self.rows
            .retain(|iteration, _| (first..=last).contains(iteration));
        self.rows.keys().copied().eq(first..=last).then_some(self)
    }

    pub(crate) fn save(&self, path: &Path) -> Result<u64, SolveError> {
        let rows: String = self.rows.values().map(|line| format!("{line}\n")).collect();
        let text = format!("{}{rows}", self.header);
        fs::create_dir_all(path.parent().expect("a sample file has a folder"))?;
        write_atomic(path, text.as_bytes())?;
        Ok(text.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_of_a_continued_run_are_joined_and_a_missing_one_is_noticed() {
        let work = tempfile::tempdir().unwrap();
        let write = |start: &str, text: &str| {
            let folder = work.path().join(folder("inlet_p")).join(start);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(FILE), text).unwrap();
        };
        write("0", "# Faces : 4\n# Time\n6\t1.5\n7\t1.6\n8\t9.9\n");
        write("10", "# Faces : 4\n# Time\n8\t1.7\n9\t1.8\n");
        let read = || PressureSamples::read(work.path(), "inlet_p", 1000).unwrap();
        assert_eq!(
            read().values(),
            [(6, 1.5), (7, 1.6), (8, 1.7), (9, 1.8)].into()
        );
        let kept = read().up_to(6, 8).unwrap();
        let copy = tempfile::tempdir().unwrap();
        kept.save(&copy.path().join(stored("inlet_p"))).unwrap();
        assert_eq!(
            fs::read_to_string(copy.path().join(stored("inlet_p"))).unwrap(),
            "# Faces : 4\n# Time\n6\t1.5\n7\t1.6\n8\t1.7\n"
        );
        assert!(read().up_to(5, 8).is_none());
        assert!(read().up_to(6, 10).is_none());
    }
}
