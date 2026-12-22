use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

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
    #[error("project {path} is locked by another writer (pid={pid:?})")]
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
    path: PathBuf,
    file: File,
}

impl ProjectLock {
    pub fn path_for(project_path: &Path) -> PathBuf {
        let mut path = project_path.as_os_str().to_owned();
        path.push(".lock");
        PathBuf::from(path)
    }

    pub fn try_acquire(project_path: &Path) -> Result<Self, ProjectLockError> {
        let lock_path = Self::path_for(project_path);
        if let Some(parent) = lock_path.parent().filter(|p| !p.as_os_str().is_empty())
            && !parent.exists()
        {
            fs::create_dir_all(parent).map_err(|source| ProjectLockError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|source| ProjectLockError::Io {
                path: lock_path.clone(),
                source,
            })?;
        match file.try_lock() {
            Ok(()) => {
                let now_ms = unix_timestamp_ms();
                let payload = serde_json::json!({
                    "pid": std::process::id(),
                    "acquired_at_ms": now_ms,
                })
                .to_string();
                let _ = file.set_len(0);
                let _ = file.seek(SeekFrom::Start(0));
                let _ = file.write_all(payload.as_bytes());
                let _ = file.sync_all();
                Ok(Self {
                    path: lock_path,
                    file,
                })
            }
            Err(TryLockError::WouldBlock) => {
                let (pid, acquired_at_ms) = read_holder_metadata(&lock_path);
                Err(ProjectLockError::Locked {
                    path: project_path.to_path_buf(),
                    pid,
                    acquired_at_ms,
                })
            }
            Err(TryLockError::Error(source)) => Err(ProjectLockError::Io {
                path: lock_path,
                source,
            }),
        }
    }

    pub fn inspect(project_path: &Path) -> Result<LockState, ProjectLockError> {
        let lock_path = Self::path_for(project_path);
        if !lock_path.exists() {
            return Ok(LockState::Available);
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|source| ProjectLockError::Io {
                path: lock_path.clone(),
                source,
            })?;
        match file.try_lock() {
            Ok(()) => {
                drop(file);
                Ok(LockState::Available)
            }
            Err(TryLockError::WouldBlock) => {
                let (pid, acquired_at_ms) = read_holder_metadata(&lock_path);
                Ok(LockState::HeldByOther {
                    pid,
                    acquired_at_ms,
                })
            }
            Err(TryLockError::Error(source)) => Err(ProjectLockError::Io {
                path: lock_path,
                source,
            }),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        let _ = self.file.set_len(0);
        let _ = self.file.sync_all();
    }
}

fn read_holder_metadata(lock_path: &Path) -> (Option<u32>, Option<u64>) {
    let Ok(raw) = fs::read_to_string(lock_path) else {
        return (None, None);
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return (None, None);
    };
    let pid = value
        .get("pid")
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok());
    let acquired_at_ms = value.get("acquired_at_ms").and_then(|v| v.as_u64());
    (pid, acquired_at_ms)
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
