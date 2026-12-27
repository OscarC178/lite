//! The three memory figures the round-1 work order asks for, side by side.
//!
//! 1. `pss`:   sum over every lite process of Pss + SwapPss x zram ratio
//!             (the research/fifteen.py method; the ratio is the global zram one,
//!             so it includes other apps' swap - a known weakness, ledger #26).
//! 2. `cg`:    lite's cgroup memory.current + memory.swap.current x zram ratio,
//!             plus memory.stat by type (anon, file, kernel, shmem, sock).
//! 3. `sys`:   machine-wide used memory (MemTotal - MemAvailable) + zram's own
//!             memory use. A test takes it before lite starts and subtracts.
//!
//! If (2) or (3) is more than 15% above (1), T1 may not be claimed.
//!
//! Round 2 (work item 4): with LITE_MEM=full the figure shown and budgeted is (1) plus shared memory that
//! the cgroup holds but no process maps (`unmapped_shmem_mb`). Not the raw cgroup
//! figure (2): that also counts file cache. Only with LITE_MEM=full; the default shows (1).

use std::fs;
use std::path::Path;

/// Pss figures of one process, in KiB.
#[derive(Default, Clone, Copy, Debug)]
pub struct Pss {
    pub pss: u64,
    pub anon: u64,
    pub file: u64,
    pub shmem: u64,
    pub swap_pss: u64,
}

/// Mac: the process's memory footprint (what Activity Monitor shows), as `pss` and `anon`.
/// Compressed memory is in it; there is no per-type split.
#[cfg(target_os = "macos")]
pub fn pss(pid: i32) -> Option<Pss> {
    let kb = crate::plat::footprint(pid)? / 1024;
    Some(Pss { pss: kb, anon: kb, ..Pss::default() })
}

/// Read /proc/<pid>/smaps_rollup. None if the process has gone or is not ours.
#[cfg(target_os = "linux")]
pub fn pss(pid: i32) -> Option<Pss> {
    let s = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    let mut p = Pss::default();
    for l in s.lines() {
        let mut it = l.split_whitespace();
        let (k, v) = (it.next()?, it.next().and_then(|v| v.parse().ok()).unwrap_or(0));
        match k {
            "Pss:" => p.pss = v,
            "Pss_Anon:" => p.anon = v,
            "Pss_File:" => p.file = v,
            "Pss_Shmem:" => p.shmem = v,
            "SwapPss:" => p.swap_pss = v,
            _ => {}
        }
    }
    Some(p)
}

/// zram compressed-to-original ratio (global, all swap on the machine) and zram's
/// total memory use in bytes. (1.0, 0) if there is no zram.
pub fn zram() -> (f64, u64) {
    let s = fs::read_to_string("/sys/block/zram0/mm_stat").unwrap_or_default();
    let f: Vec<u64> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if f.len() >= 3 && f[0] > 0 {
        (f[1] as f64 / f[0] as f64, f[2])
    } else {
        (1.0, 0)
    }
}

/// Figure 1, in MB: Pss + SwapPss x ratio summed over `pids`. Also returns raw parts.
pub fn pss_total(pids: &[i32]) -> serde_json::Value {
    let (ratio, _) = zram();
    let (mut r, mut s, mut a, mut f, mut sh) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for &p in pids {
        if let Some(x) = pss(p) {
            r += x.pss;
            s += x.swap_pss;
            a += x.anon;
            f += x.file;
            sh += x.shmem;
        }
    }
    let real = (r as f64 + s as f64 * ratio) / 1024.0;
    serde_json::json!({
        "mb": real.round(),
        "pss_mb": (r / 1024), "swap_pss_mb": (s / 1024),
        "anon_mb": (a / 1024), "file_mb": (f / 1024),
        "shmem_kb": sh,
        "zram_ratio": (ratio * 1000.0).round() / 1000.0,
        "procs": pids.len()
    })
}

/// Shared memory charged to lite's cgroup that no lite process maps, in MB: cgroup
/// shmem minus the Pss_Shmem of lite's processes (never below 0). On this machine that
/// is mostly graphics buffers (ledger #34 and #65), which Pss cannot see.
/// `pss` is the value from `pss_total`.
pub fn unmapped_shmem_mb(root: &Path, pss: &serde_json::Value) -> f64 {
    use crate::cgroup::Cg;
    let cg_shmem = Cg::mem_stat(root, &["shmem"]).first().map(|x| x.1).unwrap_or(0) as f64;
    let mapped = pss["shmem_kb"].as_f64().unwrap_or(0.0) * 1024.0;
    ((cg_shmem - mapped) / 1_048_576.0).max(0.0)
}

/// Figure 2, in MB, for lite's root cgroup.
pub fn cg_total(root: &Path) -> serde_json::Value {
    use crate::cgroup::Cg;
    let (ratio, _) = zram();
    let cur = Cg::mem_current(root);
    let swap = Cg::swap_current(root);
    let types = Cg::mem_stat(root, &["anon", "file", "kernel", "shmem", "sock", "zswap"]);
    let mut by = serde_json::Map::new();
    for (k, v) in types {
        by.insert(k, serde_json::json!(v / 1_048_576));
    }
    serde_json::json!({
        "mb": ((cur as f64 + swap as f64 * ratio) / 1_048_576.0).round(),
        "current_mb": cur / 1_048_576, "swap_mb": swap / 1_048_576,
        "by_type_mb": by
    })
}

/// Figure 3 input, in MB: machine-wide used memory now (MemTotal - MemAvailable
/// + zram's own use). Only meaningful as a difference against a baseline.
pub fn sys_used_mb() -> u64 {
    #[cfg(target_os = "macos")]
    return crate::plat::sys_used_mb();
    #[cfg(target_os = "linux")]
    linux_used_mb()
}

#[cfg(target_os = "linux")]
fn linux_used_mb() -> u64 {
    let s = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let get = |k: &str| -> u64 {
        s.lines()
            .find_map(|l| l.strip_prefix(k))
            .and_then(|v| v.split_whitespace().next())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    let used_kb = get("MemTotal:").saturating_sub(get("MemAvailable:"));
    (used_kb * 1024 + zram().1) / 1_048_576
}

/// Build 15: what the watch (tabs.rs `start_mem_thread`) has seen of each page process.
pub struct Seen {
    /// (when, resident MB), the last 3 s.
    last: std::collections::VecDeque<(std::time::Instant, u64)>,
    peak: u64,
    at: std::time::Instant,
    /// The runaway guard ended it.
    stopped: bool,
}

static WATCH: std::sync::Mutex<std::collections::BTreeMap<i32, Seen>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
/// How far back a rise is measured.
const RISE_SECS: u64 = 3;

/// Resident memory of a process, in MB; 0 once it has ended (cheap: one small file).
#[cfg(target_os = "linux")]
fn resident_mb(pid: i32) -> u64 {
    // SAFETY: sysconf only reads a constant of the system.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
    fs::read_to_string(format!("/proc/{pid}/statm")).ok().and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0) * page / 1_048_576
}
#[cfg(target_os = "macos")]
fn resident_mb(_: i32) -> u64 {
    0
}

/// The rise a runaway makes within RISE_SECS: 1000 MB, or half the cap where that is less.
pub fn runaway_rise(cap_mb: u64) -> u64 {
    1000.min(cap_mb / 2)
}

/// One reading of the page processes `pids` (with their age in ms). Gives those that rose by
/// more than `rise` MB within RISE_SECS, and how much.
pub fn watch(pids: &[(i32, u64)], rise: u64) -> Vec<(i32, u64)> {
    let now = std::time::Instant::now();
    let read: Vec<(i32, u64, u64)> = pids.iter().map(|(p, age)| (*p, *age, resident_mb(*p))).collect();
    let Ok(mut w) = WATCH.lock() else { return vec![] };
    // Kept 10 s after the last reading, for the crash message.
    w.retain(|_, s| now.duration_since(s.at).as_secs() < 10);
    let mut out = vec![];
    for (p, age, mb) in read {
        if mb == 0 {
            continue;
        }
        let s = w.entry(p).or_insert_with(|| Seen {
            // First seen while still young: all it holds is new.
            last: if age < RISE_SECS * 1000 { [(now, 0)].into() } else { Default::default() },
            peak: 0, at: now, stopped: false,
        });
        s.last.push_back((now, mb));
        while s.last.front().map(|f| now.duration_since(f.0).as_secs() >= RISE_SECS).unwrap_or(false) {
            s.last.pop_front();
        }
        s.peak = s.peak.max(mb);
        s.at = now;
        let up = mb.saturating_sub(s.last.iter().map(|x| x.1).min().unwrap_or(mb));
        if up > rise && !s.stopped {
            out.push((p, up));
        }
    }
    out
}

/// The guard is about to end `pid`.
pub fn mark_stopped(pid: i32) {
    if let Some(s) = WATCH.lock().ok().as_mut().and_then(|w| w.get_mut(&pid)) {
        s.stopped = true;
    }
}

/// A tab's page process has ended: (its peak in MB, did the guard end it?). `own`: the
/// processes the tab is known to use; else the ended one that was largest. Told once.
pub fn ended(own: &[i32]) -> Option<(u64, bool)> {
    let mut w = WATCH.lock().ok()?;
    let gone: Vec<(i32, u64)> = w.iter().filter(|(p, _)| resident_mb(**p) == 0).map(|(p, s)| (*p, s.peak)).collect();
    let pid = gone.iter().filter(|(p, _)| own.contains(p)).max_by_key(|x| x.1).or_else(|| gone.iter().max_by_key(|x| x.1))?.0;
    w.remove(&pid).map(|s| (s.peak, s.stopped))
}

#[cfg(test)]
mod tests {
    #[test]
    fn rise_for_a_cap() {
        assert_eq!(super::runaway_rise(2048), 1000);
        assert_eq!(super::runaway_rise(3000), 1000);
        assert_eq!(super::runaway_rise(900), 450);
    }
}
