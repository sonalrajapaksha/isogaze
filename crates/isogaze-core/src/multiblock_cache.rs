use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime},
};

pub const INDEX_CACHE_DIR_ENV: &str = "ISOGAZE_INDEX_CACHE_DIR";
pub const MAX_CACHE_ENTRIES: usize = 64;
pub const MAX_CACHE_BYTES: u64 = 1 << 30;
const STALE_TEMP_AGE: Duration = Duration::from_secs(3600);
const INDEX_MAGIC_PREFIX: &[u8; 7] = b"IGMBIDX";

pub fn cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(INDEX_CACHE_DIR_ENV).filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let home = || {
        std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "macos") {
        return home().map(|h| h.join("Library/Caches/isogaze/index"));
    }
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(xdg).join("isogaze/index"));
    }
    home().map(|h| h.join(".cache/isogaze/index"))
}

fn fnv(bytes: &[u8], seed: u64) -> u64 {
    bytes.iter().fold(seed, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

pub fn index_path_for(manifest_path: &Path) -> Option<PathBuf> {
    let canonical = fs::canonicalize(manifest_path).ok()?;
    let bytes = canonical.as_os_str().as_encoded_bytes();
    Some(cache_dir()?.join(format!(
        "{:016x}{:016x}.igidx",
        fnv(bytes, 0xcbf2_9ce4_8422_2325),
        fnv(bytes, 0x8422_2325_cbf2_9ce4)
    )))
}

pub fn prepare_dir(dir: &Path) -> std::io::Result<()> {
    let existed = match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => true,
        Ok(_) => return Err(std::io::Error::other("index cache is not a directory")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if existed {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn owned_stem(name: &str) -> Option<&str> {
    let stem = name.get(..32)?;
    stem.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        .then_some(stem)
}

fn is_owned_index_name(name: &str) -> bool {
    owned_stem(name).is_some() && name.get(32..) == Some(".igidx")
}

fn is_owned_temp_name(name: &str) -> bool {
    owned_stem(name).is_some() && name.get(32..).is_some_and(|r| r.starts_with(".tmp-"))
}

fn is_ours(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let mut head = [0u8; 7];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head == INDEX_MAGIC_PREFIX
}

pub fn may_replace(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        Ok(_) => is_ours(path),
    }
}

pub fn prune(dir: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta.modified().unwrap_or(now);
        if is_owned_temp_name(&name) {
            if meta.is_file() && now.duration_since(modified).unwrap_or_default() > STALE_TEMP_AGE {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        if is_owned_index_name(&name) && is_ours(&path) {
            files.push((modified, meta.len(), path));
        }
    }
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    let mut count = files.len();
    for (_, len, path) in files {
        if count <= MAX_CACHE_ENTRIES && total <= MAX_CACHE_BYTES {
            break;
        }
        if path == keep {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            count -= 1;
            total = total.saturating_sub(len);
        }
    }
}

static BUSY: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

pub struct OpenGuard(PathBuf);

impl Drop for OpenGuard {
    fn drop(&mut self) {
        if let Ok(mut busy) = BUSY.get_or_init(Default::default).lock() {
            busy.remove(&self.0);
        }
    }
}

pub fn lock_manifest(manifest_path: &Path, cancelled: &dyn Fn() -> bool) -> Option<OpenGuard> {
    let key = fs::canonicalize(manifest_path).unwrap_or_else(|_| manifest_path.into());
    loop {
        if cancelled() {
            return None;
        }
        {
            let mut busy = BUSY.get_or_init(Default::default).lock().ok()?;
            if busy.insert(key.clone()) {
                return Some(OpenGuard(key));
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
