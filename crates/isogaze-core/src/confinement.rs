use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone)]
pub struct FilesystemConfinement {
    pub readable: Vec<PathBuf>,
    pub runtime: Vec<PathBuf>,
    pub staging: PathBuf,
}

impl FilesystemConfinement {
    pub fn available() -> bool {
        #[cfg(target_os = "macos")]
        return Path::new("/usr/bin/sandbox-exec").is_file();
        #[cfg(all(
            target_os = "linux",
            any(target_arch = "aarch64", target_arch = "x86_64")
        ))]
        return linux::available();
        #[cfg(not(any(
            target_os = "macos",
            all(
                target_os = "linux",
                any(target_arch = "aarch64", target_arch = "x86_64")
            )
        )))]
        false
    }

    pub fn command(&self, program: &Path) -> io::Result<Command> {
        if !self.staging.is_absolute() || !self.staging.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "confinement needs an absolute staging directory",
            ));
        }
        let mut command = self.platform_command(program)?;
        command.current_dir(&self.staging);
        Ok(command)
    }

    #[cfg(target_os = "macos")]
    fn platform_command(&self, program: &Path) -> io::Result<Command> {
        use std::fmt::Write;

        let mut command = Command::new("/usr/bin/sandbox-exec");
        let mut profile = String::from(
            "(version 1)(deny default)(allow process-exec sysctl-read file-read-metadata)",
        );
        if Path::new("/System/Library/Sandbox/Profiles/dyld-support.sb").is_file() {
            profile.push_str(r#"(import "dyld-support.sb")"#);
        }
        profile.push_str(
            r#"(allow file-read* file-map-executable (subpath "/System/Library") (subpath "/usr/lib") (literal "/dev/null"))"#,
        );
        command.arg("-D").arg(parameter("STAGING", &self.staging));
        profile.push_str(r#"(allow file-read* file-write* (subpath (param "STAGING")))"#);
        for (index, (path, operations)) in self
            .readable
            .iter()
            .map(|path| (path, "file-read*"))
            .chain(
                self.runtime
                    .iter()
                    .map(|path| (path, "file-read* file-map-executable")),
            )
            .enumerate()
        {
            let name = format!("PATH_{index}");
            let filter = if path.is_dir() { "subpath" } else { "literal" };
            command.arg("-D").arg(parameter(&name, path));
            write!(
                profile,
                "(allow {operations} ({filter} (param \"{name}\")))"
            )
            .expect("writing to a string");
        }
        command.arg("-p").arg(profile).arg(program);
        Ok(command)
    }

    #[cfg(all(
        target_os = "linux",
        any(target_arch = "aarch64", target_arch = "x86_64")
    ))]
    fn platform_command(&self, program: &Path) -> io::Result<Command> {
        linux::command(self, program)
    }

    #[cfg(not(any(
        target_os = "macos",
        all(
            target_os = "linux",
            any(target_arch = "aarch64", target_arch = "x86_64")
        )
    )))]
    fn platform_command(&self, _program: &Path) -> io::Result<Command> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "filesystem confinement is unavailable",
        ))
    }
}

#[cfg(target_os = "macos")]
fn parameter(name: &str, path: &Path) -> std::ffi::OsString {
    let mut value = std::ffi::OsString::from(format!("{name}="));
    value.push(path);
    value
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
mod linux {
    use super::*;
    use std::{
        fs::OpenOptions,
        mem::size_of,
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd},
            unix::{fs::OpenOptionsExt, process::CommandExt},
        },
    };

    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const REMOVE_DIR: u64 = 1 << 4;
    const REMOVE_FILE: u64 = 1 << 5;
    const MAKE_DIR: u64 = 1 << 7;
    const MAKE_REG: u64 = 1 << 8;
    const MAKE_SYM: u64 = 1 << 12;
    const REFER: u64 = 1 << 13;
    const TRUNCATE: u64 = 1 << 14;
    const READ: u64 = READ_FILE | READ_DIR;
    const STAGING: u64 = READ
        | WRITE_FILE
        | REMOVE_DIR
        | REMOVE_FILE
        | MAKE_DIR
        | MAKE_REG
        | MAKE_SYM
        | REFER
        | TRUNCATE;

    #[repr(C, packed)]
    struct PathRule {
        access: u64,
        fd: libc::c_int,
    }

    pub(super) fn available() -> bool {
        let abi = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                std::ptr::null::<u64>(),
                0usize,
                1u32,
            )
        };
        abi >= 3
    }

    pub(super) fn command(policy: &FilesystemConfinement, program: &Path) -> io::Result<Command> {
        if !available() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Landlock ABI 3 is required",
            ));
        }
        let access = (TRUNCATE << 1) - 1;
        let fd = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                &access,
                size_of::<u64>(),
                0u32,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let ruleset = unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) };
        for path in &policy.readable {
            add_rule(&ruleset, path, READ)?;
        }
        for path in &policy.runtime {
            add_rule(&ruleset, path, READ | EXECUTE)?;
        }
        for path in [
            "/lib",
            "/lib64",
            "/usr/lib",
            "/usr/lib64",
            "/etc/ld.so.cache",
            "/dev/null",
        ] {
            let path = Path::new(path);
            if path.exists() {
                add_rule(&ruleset, path, READ | EXECUTE)?;
            }
        }
        add_rule(&ruleset, &policy.staging, STAGING)?;

        let mut command = Command::new(program);
        unsafe {
            command.pre_exec(move || {
                syscall_result(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into())?;
                syscall_result(libc::syscall(
                    libc::SYS_landlock_restrict_self,
                    ruleset.as_raw_fd(),
                    0u32,
                ))?;
                deny_sockets()
            });
        }
        Ok(command)
    }

    fn add_rule(ruleset: &OwnedFd, path: &Path, mut access: u64) -> io::Result<()> {
        let path = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH)
            .open(path)?;
        if !path.metadata()?.is_dir() {
            access &= EXECUTE | READ_FILE | WRITE_FILE | TRUNCATE;
        }
        let rule = PathRule {
            access,
            fd: path.as_raw_fd(),
        };
        syscall_result(unsafe {
            libc::syscall(
                libc::SYS_landlock_add_rule,
                ruleset.as_raw_fd(),
                1u32,
                &rule,
                0u32,
            )
        })
    }

    fn deny_sockets() -> io::Result<()> {
        const LOAD: u16 = (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16;
        const EQUAL: u16 = (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16;
        #[cfg(target_arch = "x86_64")]
        const AT_LEAST: u16 = (libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K) as u16;
        const RETURN: u16 = (libc::BPF_RET | libc::BPF_K) as u16;
        #[cfg(target_arch = "aarch64")]
        const ARCH: u32 = 0xc000_00b7;
        #[cfg(target_arch = "x86_64")]
        const ARCH: u32 = 0xc000_003e;
        let instruction = |code, k, jt, jf| libc::sock_filter { code, jt, jf, k };
        let filter = [
            instruction(LOAD, 4, 0, 0),
            instruction(EQUAL, ARCH, 1, 0),
            instruction(RETURN, libc::SECCOMP_RET_KILL_PROCESS, 0, 0),
            instruction(LOAD, 0, 0, 0),
            #[cfg(target_arch = "x86_64")]
            instruction(AT_LEAST, 0x4000_0000, 2, 0),
            instruction(EQUAL, libc::SYS_socket as u32, 1, 0),
            instruction(EQUAL, libc::SYS_io_uring_setup as u32, 0, 1),
            instruction(RETURN, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32, 0, 0),
            instruction(RETURN, libc::SECCOMP_RET_ALLOW, 0, 0),
        ];
        let program = libc::sock_fprog {
            len: filter.len() as u16,
            filter: filter.as_ptr().cast_mut(),
        };
        syscall_result(unsafe {
            libc::syscall(
                libc::SYS_seccomp,
                libc::SECCOMP_SET_MODE_FILTER,
                0u32,
                &program,
            )
        })
    }

    fn syscall_result(value: libc::c_long) -> io::Result<()> {
        if value < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}
