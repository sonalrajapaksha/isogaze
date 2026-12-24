use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::sidecar::{open_regular, read_regular};

const HOLDER_BYTES: u64 = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockState {
    Available,
    HeldByOther {
        pid: Option<u32>,
        acquired_at_ms: Option<u64>,
    },
}

#[derive(Debug, Error)]
pub enum ProjectLockError {
    #[error(
        "project {} is locked by another writer{}. Wait for it to finish, then try again",
        path.display(),
        pid.map_or_else(String::new, |pid| format!(" (process {pid})"))
    )]
    Locked {
        path: PathBuf,
        pid: Option<u32>,
        acquired_at_ms: Option<u64>,
    },
    #[error("failed to access project lock {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

#[derive(Debug)]
pub struct ProjectLock {
    project_path: PathBuf,
    path: PathBuf,
    description: File,
    holder: File,
    writer: File,
}

impl ProjectLock {
    pub fn path_for(project_path: &Path) -> PathBuf {
        beside(project_path, ".lock")
    }

    pub fn holder_path_for(project_path: &Path) -> PathBuf {
        beside(project_path, ".lock.holder")
    }

    fn description_path_for(project_path: &Path) -> PathBuf {
        if cfg!(windows) {
            beside(project_path, ".lock.writer")
        } else {
            Self::holder_path_for(project_path)
        }
    }

    pub fn try_acquire(project_path: &Path) -> Result<Self, ProjectLockError> {
        if let Some(parent) = project_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|source| ProjectLockError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let project_path = resolve_project_path(project_path);
        if project_path.is_symlink() {
            return Err(ProjectLockError::Io {
                path: project_path,
                source: io::Error::new(
                    io::ErrorKind::NotFound,
                    "the link to the project leads to no file",
                ),
            });
        }
        let path = Self::path_for(&project_path);
        let writer = open_to_write(&path)?;
        match writer.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                let (pid, acquired_at_ms) = read_holder(&Self::description_path_for(&project_path));
                return Err(ProjectLockError::Locked {
                    path: project_path,
                    pid,
                    acquired_at_ms,
                });
            }
            Err(TryLockError::Error(source)) => return Err(ProjectLockError::Io { path, source }),
        }
        let holder_path = Self::holder_path_for(&project_path);
        let holder = open_to_write(&holder_path)?;
        holder.lock().map_err(|source| ProjectLockError::Io {
            path: holder_path,
            source,
        })?;
        let mut description = open_to_write(&Self::description_path_for(&project_path))?;
        describe_holder(&mut description);
        Ok(Self {
            project_path,
            path,
            description,
            holder,
            writer,
        })
    }

    pub fn inspect(project_path: &Path) -> Result<LockState, ProjectLockError> {
        let project_path = resolve_project_path(project_path);
        let path = Self::holder_path_for(&project_path);
        let holder = match open_regular(OpenOptions::new().read(true), &path) {
            Ok(holder) => holder,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(LockState::Available);
            }
            Err(source) => return Err(ProjectLockError::Io { path, source }),
        };
        match holder.try_lock_shared() {
            Ok(()) => Ok(LockState::Available),
            Err(TryLockError::WouldBlock) => {
                let (pid, acquired_at_ms) = read_holder(&Self::description_path_for(&project_path));
                Ok(LockState::HeldByOther {
                    pid,
                    acquired_at_ms,
                })
            }
            Err(TryLockError::Error(source)) => Err(ProjectLockError::Io { path, source }),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn project_path(&self) -> &Path {
        &self.project_path
    }
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        let _ = self.description.set_len(0);
        let _ = self.holder.unlock();
        let _ = self.writer.unlock();
    }
}

pub(crate) fn beside(project_path: &Path, suffix: &str) -> PathBuf {
    let mut path = project_path.as_os_str().to_owned();
    path.push(suffix);
    PathBuf::from(path)
}

pub fn resolve_project_path(project_path: &Path) -> PathBuf {
    if let Ok(path) = project_path.canonicalize() {
        return path;
    }
    let parent = project_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match (parent.canonicalize(), project_path.file_name()) {
        (Ok(parent), Some(name)) => parent.join(name),
        _ => project_path.to_path_buf(),
    }
}

fn open_to_write(path: &Path) -> Result<File, ProjectLockError> {
    open_regular(
        OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false),
        path,
    )
    .map_err(|source| ProjectLockError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn describe_holder(holder: &mut File) {
    let details = serde_json::json!({
        "pid": std::process::id(),
        "acquired_at_ms": unix_timestamp_ms(),
    })
    .to_string();
    let _ = holder
        .set_len(0)
        .and_then(|()| holder.seek(SeekFrom::Start(0)))
        .and_then(|_| holder.write_all(details.as_bytes()));
}

fn read_holder(path: &Path) -> (Option<u32>, Option<u64>) {
    let details: serde_json::Value = read_regular(path, HOLDER_BYTES)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    (
        details["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok()),
        details["acquired_at_ms"].as_u64(),
    )
}

pub(crate) fn unix_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_writer_lock_blocks_concurrent_writer_and_recovers_on_drop() {
        let dir = std::env::temp_dir().join(format!("isogaze-lock-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let project = dir.join("project.json");

        assert_eq!(
            ProjectLock::inspect(&project).unwrap(),
            LockState::Available
        );

        let first = ProjectLock::try_acquire(&project).unwrap();
        assert!(matches!(
            ProjectLock::inspect(&project).unwrap(),
            LockState::HeldByOther { pid: Some(p), .. } if p == std::process::id()
        ));
        assert!(matches!(
            ProjectLock::try_acquire(&project),
            Err(ProjectLockError::Locked { pid: Some(p), .. }) if p == std::process::id()
        ));

        drop(first);
        assert_eq!(
            ProjectLock::inspect(&project).unwrap(),
            LockState::Available
        );
        let second = ProjectLock::try_acquire(&project).unwrap();
        drop(second);
        let _ = fs::remove_dir_all(&dir);
    }
}
