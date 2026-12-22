use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

static HELD_LOCKS: OnceLock<Mutex<BTreeSet<PathBuf>>> = OnceLock::new();

fn held_locks() -> &'static Mutex<BTreeSet<PathBuf>> {
    HELD_LOCKS.get_or_init(|| Mutex::new(BTreeSet::new()))
}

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
    canonical_key: PathBuf,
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
        let canonical_key = fs::canonicalize(&lock_path).unwrap_or_else(|_| lock_path.clone());
        {
            let mut held = held_locks().lock().expect("lock table poisoned");
            if held.contains(&canonical_key) {
                let (pid, acquired_at_ms) = read_holder_metadata(&lock_path);
                return Err(ProjectLockError::Locked {
                    path: project_path.to_path_buf(),
                    pid: pid.or_else(|| Some(std::process::id())),
                    acquired_at_ms,
                });
            }
            if let Err(err) = os_try_lock_exclusive(&file) {
                if is_would_block(&err) {
                    let (pid, acquired_at_ms) = read_holder_metadata(&lock_path);
                    let pid = os_lock_holder_pid(&file).or(pid);
                    return Err(ProjectLockError::Locked {
                        path: project_path.to_path_buf(),
                        pid,
                        acquired_at_ms,
                    });
                }
                return Err(ProjectLockError::Io {
                    path: lock_path,
                    source: err,
                });
            }
            held.insert(canonical_key.clone());
        }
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
            canonical_key,
            file,
        })
    }

    pub fn inspect(project_path: &Path) -> Result<LockState, ProjectLockError> {
        let lock_path = Self::path_for(project_path);
        if !lock_path.exists() {
            return Ok(LockState::Available);
        }
        let canonical_key = fs::canonicalize(&lock_path).unwrap_or_else(|_| lock_path.clone());
        if held_locks()
            .lock()
            .expect("lock table poisoned")
            .contains(&canonical_key)
        {
            let (pid, acquired_at_ms) = read_holder_metadata(&lock_path);
            return Ok(LockState::HeldByOther {
                pid: pid.or_else(|| Some(std::process::id())),
                acquired_at_ms,
            });
        }
        let file = OpenOptions::new()
            .read(true)
            .open(&lock_path)
            .map_err(|source| ProjectLockError::Io {
                path: lock_path.clone(),
                source,
            })?;
        match os_inspect_lock(&file, &lock_path) {
            Ok(state) => Ok(state),
            Err(source) => Err(ProjectLockError::Io {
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
        os_unlock(&self.file);
        if let Ok(mut held) = held_locks().lock() {
            held.remove(&self.canonical_key);
        }
    }
}

#[cfg(unix)]
fn os_try_lock_exclusive(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let flock = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: libc::F_WRLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
    };
    let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &flock) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(unix)]
fn os_unlock(file: &File) {
    use std::os::fd::AsRawFd;
    let flock = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: libc::F_UNLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
    };
    unsafe {
        let _ = libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &flock);
    }
}

#[cfg(unix)]
fn os_lock_holder_pid(file: &File) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let mut flock = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: libc::F_WRLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
    };
    let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut flock) };
    if rc == 0 && flock.l_type != libc::F_UNLCK as libc::c_short && flock.l_pid > 0 {
        u32::try_from(flock.l_pid).ok()
    } else {
        None
    }
}

#[cfg(unix)]
fn os_inspect_lock(file: &File, lock_path: &Path) -> io::Result<LockState> {
    use std::os::fd::AsRawFd;
    let mut flock = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: libc::F_WRLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
    };
    let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut flock) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    if flock.l_type == libc::F_UNLCK as libc::c_short {
        Ok(LockState::Available)
    } else {
        let (meta_pid, acquired_at_ms) = read_holder_metadata(lock_path);
        let pid = u32::try_from(flock.l_pid).ok().or(meta_pid);
        Ok(LockState::HeldByOther {
            pid,
            acquired_at_ms,
        })
    }
}

#[cfg(unix)]
fn is_would_block(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(code) if code == libc::EAGAIN || code == libc::EACCES
    )
}

#[cfg(not(unix))]
fn os_try_lock_exclusive(file: &File) -> io::Result<()> {
    match file.try_lock() {
        Ok(()) => Ok(()),
        Err(std::fs::TryLockError::WouldBlock) => Err(io::Error::from(io::ErrorKind::WouldBlock)),
        Err(std::fs::TryLockError::Error(err)) => Err(err),
    }
}

#[cfg(not(unix))]
fn os_unlock(_file: &File) {}

#[cfg(not(unix))]
fn os_lock_holder_pid(_file: &File) -> Option<u32> {
    None
}

#[cfg(not(unix))]
fn os_inspect_lock(file: &File, lock_path: &Path) -> io::Result<LockState> {
    match file.try_lock_shared() {
        Ok(()) => Ok(LockState::Available),
        Err(std::fs::TryLockError::WouldBlock) => {
            let (pid, acquired_at_ms) = read_holder_metadata(lock_path);
            Ok(LockState::HeldByOther {
                pid,
                acquired_at_ms,
            })
        }
        Err(std::fs::TryLockError::Error(err)) => Err(err),
    }
}

#[cfg(not(unix))]
fn is_would_block(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::WouldBlock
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
