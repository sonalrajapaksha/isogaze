use std::{
    ffi::OsString,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use thiserror::Error;

#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[derive(Debug, Error)]
#[error(
    "{} already holds the new content, but a later step failed, so a power failure could still bring the earlier state back: {source}",
    path.display()
)]
struct Unsynced {
    path: PathBuf,
    source: io::Error,
}

static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);

pub fn open_regular(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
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
    let file = options
        .open(path)
        .map_err(|error| match fs::symlink_metadata(path) {
            Ok(metadata) if !metadata.is_file() => not_regular(path),
            _ => error,
        })?;
    if is_unshared_file(&file.metadata()?) {
        Ok(file)
    } else {
        Err(not_regular(path))
    }
}

pub fn read_regular(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let file = match open_regular(OpenOptions::new().read(true), path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("{} is larger than {limit} bytes", path.display()),
        ));
    }
    Ok(Some(bytes))
}

pub fn replace_regular(path: &Path, bytes: &[u8]) -> io::Result<()> {
    require_regular_or_missing(path)?;
    write_atomic(path, bytes)
}

pub fn require_regular_or_missing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if is_unshared_file(&metadata) => Ok(()),
        Ok(_) => Err(not_regular(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn keep_copy(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let mut number = 1;
    loop {
        let copy = numbered(path, number);
        match read_regular(&copy, bytes.len() as u64) {
            Ok(Some(kept)) if kept == bytes => return Ok(copy),
            Ok(Some(_)) => {}
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {}
            Err(error) => return Err(error),
            Ok(None) => match write_new(&copy, bytes) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                written => return written.map(|()| copy),
            },
        }
        number += 1;
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(path, |file| file.write_all(bytes))
}

pub(crate) fn write_atomic_with(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let parent = directory_of(path);
    fs::create_dir_all(parent)?;
    let (temporary, mut file) = create_temporary(parent, path)?;
    let written = write(&mut file)
        .and_then(|()| match fs::metadata(path) {
            Ok(metadata) => file.set_permissions(metadata.permissions()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        })
        .and_then(|()| file.sync_all());
    drop(file);
    written
        .and_then(|()| fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })?;
    sync_replaced(path)
}

pub fn sync_replaced(path: &Path) -> io::Result<()> {
    sync_directory(directory_of(path)).map_err(|source| {
        io::Error::new(
            source.kind(),
            Unsynced {
                path: path.to_path_buf(),
                source,
            },
        )
    })
}

pub fn was_replaced(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Unsynced>())
}

fn directory_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

#[cfg(unix)]
pub fn sync_directory(directory: &Path) -> io::Result<()> {
    match File::open(directory)?.sync_all() {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
            ) =>
        {
            Ok(())
        }
        synced => synced,
    }
}

#[cfg(not(unix))]
pub fn sync_directory(_: &Path) -> io::Result<()> {
    Ok(())
}

fn numbered(path: &Path, number: u32) -> PathBuf {
    if number == 1 {
        return path.to_path_buf();
    }
    let mut name = path.file_stem().unwrap_or_default().to_owned();
    name.push(format!("-{number}"));
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.inspect_err(|_| {
        let _ = fs::remove_file(path);
    })?;
    sync_directory(path.parent().unwrap_or(Path::new(".")))
}

fn create_temporary(parent: &Path, path: &Path) -> io::Result<(PathBuf, File)> {
    loop {
        let mut name = OsString::from(".");
        name.push(path.file_name().unwrap_or_default());
        name.push(format!(
            ".isogaze.tmp.{}.{}",
            std::process::id(),
            NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed)
        ));
        let temporary = parent.join(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => return Ok((temporary, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(unix)]
fn is_unshared_file(metadata: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.is_file() && metadata.nlink() <= 1
}

#[cfg(not(unix))]
fn is_unshared_file(metadata: &Metadata) -> bool {
    metadata.is_file()
}

fn not_regular(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{} must be a regular file and not a link. Check it, move it to another folder, then try again",
            path.display()
        ),
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn a_replaced_file_keeps_its_mode_and_leaves_no_temporary_file() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("project.json");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o664)).unwrap();
        write_atomic(&file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o664);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_link_with_the_name_of_a_temporary_file_is_not_followed() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("target");
        fs::write(&target, "work").unwrap();
        let next = NEXT_TEMPORARY.load(Ordering::Relaxed);
        for number in next..next + 500 {
            let name = format!(".project.json.isogaze.tmp.{}.{number}", std::process::id());
            symlink(&target, root.path().join(name)).unwrap();
        }
        write_atomic(&root.path().join("project.json"), b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"work");
    }

    #[test]
    fn a_directory_a_link_and_a_pipe_are_not_regular() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("record");
        let refused = || {
            for error in [
                read_regular(&path, 10).unwrap_err(),
                replace_regular(&path, b"new").unwrap_err(),
            ] {
                assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
            }
        };
        fs::create_dir(&path).unwrap();
        refused();
        fs::remove_dir(&path).unwrap();
        symlink(root.path().join("missing"), &path).unwrap();
        refused();
        fs::remove_file(&path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        refused();
        fs::remove_file(&path).unwrap();
        assert_eq!(read_regular(&path, 10).unwrap(), None);
        replace_regular(&path, b"new").unwrap();
        assert_eq!(read_regular(&path, 3).unwrap().unwrap(), b"new");
        let large = read_regular(&path, 2).unwrap_err();
        assert_eq!(large.kind(), io::ErrorKind::FileTooLarge);
    }
}
