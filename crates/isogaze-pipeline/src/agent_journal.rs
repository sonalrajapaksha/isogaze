use crate::engineer_override::utc_time;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const SUFFIX: &str = ".agent.jsonl";
#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const TAIL_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug)]
pub struct AgentJournal(File);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub request_id: u64,
    pub decision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct JournalTail {
    pub entries: Vec<JournalEntry>,
    pub unreadable_lines: usize,
    pub older_entries_omitted: bool,
}

impl From<File> for AgentJournal {
    fn from(file: File) -> Self {
        Self(file)
    }
}

impl AgentJournal {
    pub fn path_for(project: &Path) -> PathBuf {
        let mut path = project.as_os_str().to_owned();
        path.push(SUFFIX);
        path.into()
    }

    pub fn open(project: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.create(true).read(true).append(true);
        let mut file = open_regular(&mut options, &Self::path_for(project))?;
        exclusively(&mut file, |file| {
            if ends_inside_a_line(file)? {
                file.write_all(b"\n")?;
            }
            Ok(())
        })?;
        Ok(Self(file))
    }

    pub fn append(&mut self, mut entry: Value) -> io::Result<()> {
        entry["recorded_at"] = json!(utc_time(SystemTime::now()));
        exclusively(&mut self.0, |file| {
            file.write_all(format!("{entry}\n").as_bytes())
        })
    }

    pub fn read_tail(project: &Path, limit: usize) -> io::Result<JournalTail> {
        let mut file = match open_regular(OpenOptions::new().read(true), &Self::path_for(project)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(JournalTail::default());
            }
            Err(error) => return Err(error),
        };
        file.lock_shared()?;
        let length = file.metadata()?.len();
        let start = length.saturating_sub(TAIL_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
        let mut lines: Vec<&[u8]> = bytes.split(|byte| *byte == b'\n').collect();
        if start > 0 {
            lines.remove(0);
        }
        lines.retain(|line| !line.is_empty());
        let omitted = lines.len().saturating_sub(limit);
        let mut tail = JournalTail {
            older_entries_omitted: start > 0 || omitted > 0,
            ..JournalTail::default()
        };
        for line in &lines[omitted..] {
            match serde_json::from_slice(line) {
                Ok(entry) => tail.entries.push(entry),
                Err(_) => tail.unreadable_lines += 1,
            }
        }
        Ok(tail)
    }

    pub fn next_request_id() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64
    }
}

fn exclusively(file: &mut File, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    file.lock()?;
    let written = write(file);
    file.unlock()?;
    written
}

fn ends_inside_a_line(file: &mut File) -> io::Result<bool> {
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    Ok(last != *b"\n")
}

fn open_regular(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Project journal must be a regular file",
        )
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(|error| {
        if fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.is_file()) {
            invalid()
        } else {
            error
        }
    })?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_link_or_directory_is_not_a_journal() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project.json");
        let journal = AgentJournal::path_for(&project);
        let target = root.path().join("target");
        fs::write(&target, "existing data").unwrap();
        let refused = || {
            assert_eq!(
                AgentJournal::open(&project).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
            assert!(AgentJournal::read_tail(&project, 10).is_err());
        };
        std::os::unix::fs::symlink(&target, &journal).unwrap();
        refused();
        assert_eq!(fs::read_to_string(&target).unwrap(), "existing data");
        fs::remove_file(&journal).unwrap();
        fs::create_dir(&journal).unwrap();
        refused();
        fs::remove_dir(&journal).unwrap();
        AgentJournal::open(&project).unwrap();
        assert!(journal.is_file());
    }

    #[test]
    fn long_entries_from_two_writers_do_not_mix() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project.json");
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let project = &project;
                scope.spawn(move || {
                    let mut journal = AgentJournal::open(project).unwrap();
                    for _ in 0..20 {
                        let text = writer.to_string().repeat(20_000);
                        let entry =
                            json!({"request_id":writer,"decision":"allowed","summary":text});
                        journal.append(entry).unwrap();
                    }
                });
            }
        });
        let tail = AgentJournal::read_tail(&project, 100).unwrap();
        assert_eq!((tail.entries.len(), tail.unreadable_lines), (80, 0));
    }

    #[test]
    fn the_tail_keeps_the_newest_entries_and_counts_damaged_lines() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project.json");
        assert_eq!(
            AgentJournal::read_tail(&project, 5).unwrap(),
            JournalTail::default()
        );
        fs::write(
            AgentJournal::path_for(&project),
            "{\"request_id\":1,\"decision\":\"received\"}\n{\"request_id\":2,\"dec",
        )
        .unwrap();
        let mut journal = AgentJournal::open(&project).unwrap();
        for id in 3..5 {
            journal
                .append(json!({"request_id":id,"decision":"allowed"}))
                .unwrap();
        }
        let tail = AgentJournal::read_tail(&project, 3).unwrap();
        let ids: Vec<_> = tail.entries.iter().map(|entry| entry.request_id).collect();
        assert_eq!(ids, [3, 4]);
        assert_eq!(tail.unreadable_lines, 1);
        assert!(tail.older_entries_omitted);
        assert!(tail.entries[0].recorded_at.is_some());
    }
}
