//! Sampling of an adapter process group's memory footprint.
//!
//! macOS reports `phys_footprint` through libproc, the figure Activity Monitor and
//! `/usr/bin/time -l` call "peak memory footprint". Linux reports resident set size from
//! `/proc`. Samples are taken by the supervisor's poll loop, so a spike shorter than one poll
//! interval can be missed. Other platforms have no sampler and callers must refuse a limit.

/// One observation of a process group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FootprintSample {
    /// Sum over live group members at this instant.
    pub current: u64,
    /// Largest value the kernel has recorded for the group leader, when the platform tracks it.
    pub leader_peak: u64,
}

impl FootprintSample {
    pub fn observed(self) -> u64 {
        self.current.max(self.leader_peak)
    }
}

/// Whether this build can sample a process group's memory at all.
pub const fn sampling_available() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux"))
}

/// What the figure measures on this platform, for evidence labels.
pub const fn metric_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "phys_footprint"
    } else if cfg!(target_os = "linux") {
        "rss"
    } else {
        "unavailable"
    }
}

#[cfg(target_os = "macos")]
pub fn sample_group(leader: i32) -> Option<FootprintSample> {
    use std::ffi::c_void;
    let mut pids = [0i32; 1024];
    let bytes = unsafe {
        // `proc_listpgrppids` returns a count rather than bytes; the underlying call with
        // PROC_PGRP_ONLY (2) returns bytes, which is what the arithmetic below expects.
        libc::proc_listpids(
            2,
            leader as u32,
            pids.as_mut_ptr().cast::<c_void>(),
            std::mem::size_of_val(&pids) as libc::c_int,
        )
    };
    if bytes <= 0 {
        return None;
    }
    let count = (bytes as usize / std::mem::size_of::<i32>()).min(pids.len());
    let mut current = 0u64;
    let mut leader_peak = 0u64;
    let mut seen = false;
    for &pid in &pids[..count] {
        if pid <= 0 {
            continue;
        }
        let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
        let status = unsafe {
            libc::proc_pid_rusage(
                pid,
                libc::RUSAGE_INFO_V4,
                (&mut info as *mut libc::rusage_info_v4).cast::<libc::rusage_info_t>(),
            )
        };
        if status != 0 {
            continue;
        }
        seen = true;
        current += info.ri_phys_footprint;
        if pid == leader {
            leader_peak = info.ri_lifetime_max_phys_footprint;
        }
    }
    seen.then_some(FootprintSample {
        current,
        leader_peak,
    })
}

#[cfg(target_os = "linux")]
pub fn sample_group(leader: i32) -> Option<FootprintSample> {
    let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
    let mut current = 0u64;
    let mut leader_peak = 0u64;
    let mut seen = false;
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
        else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // The command name may contain spaces; fields after the closing parenthesis are fixed.
        let Some(rest) = stat.rsplit_once(')').map(|(_, rest)| rest) else {
            continue;
        };
        let mut fields = rest.split_whitespace();
        let pgrp = fields.nth(2).and_then(|v| v.parse::<i32>().ok());
        if pgrp != Some(leader) {
            continue;
        }
        let Ok(statm) = std::fs::read_to_string(entry.path().join("statm")) else {
            continue;
        };
        let Some(pages) = statm
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<u64>().ok())
        else {
            continue;
        };
        seen = true;
        current += pages * page;
        if pid == leader
            && let Ok(status) = std::fs::read_to_string(entry.path().join("status"))
            && let Some(kib) = status
                .lines()
                .find_map(|line| line.strip_prefix("VmHWM:"))
                .and_then(|v| v.split_whitespace().next())
                .and_then(|v| v.parse::<u64>().ok())
        {
            leader_peak = kib * 1024;
        }
    }
    seen.then_some(FootprintSample {
        current,
        leader_peak,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn sample_group(_leader: i32) -> Option<FootprintSample> {
    None
}
