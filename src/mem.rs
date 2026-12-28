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
    /// (when, MB held), the last 3 s.
    last: std::collections::VecDeque<(std::time::Instant, u64)>,
    peak: u64,
    at: std::time::Instant,
    /// The runaway guard ended it.
    stopped: bool,
    /// Its end was judged for one tab already: was it for memory? Tabs that share the process
    /// (a real pop-up and its opener) get the same answer.
    verdict: Option<bool>,
    /// The kernel's own high-water mark of the tab's group, counted from when this process was
    /// first seen: a page can rise and be killed between two readings.
    top: Option<fs::File>,
}

/// `memory.peak` of the tab group `pid` is in, set to count from now. None outside a tab's
/// group (the main one holds much else). A kernel that cannot set it counts the group's life.
#[cfg(target_os = "linux")]
fn high_water(pid: i32) -> Option<fs::File> {
    use std::io::Write;
    let own = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let dir = own.lines().find_map(|l| l.strip_prefix("0::"))?.trim().to_string();
    let tab = dir.rsplit('/').next()?.strip_prefix('t')?;
    tab.parse::<u32>().ok()?;
    let p = format!("/sys/fs/cgroup{dir}/memory.peak");
    match fs::OpenOptions::new().read(true).write(true).open(&p) {
        Ok(mut f) => {
            let _ = f.write_all(b"1");
            Some(f)
        }
        Err(_) => fs::File::open(&p).ok(),
    }
}
#[cfg(target_os = "macos")]
fn high_water(_: i32) -> Option<fs::File> {
    None
}

/// What a `high_water` file says now, in MB; 0 when it cannot be read.
fn top_mb(f: &fs::File) -> u64 {
    use std::io::{Read, Seek};
    let (mut f, mut s) = (f, String::new());
    let _ = f.rewind();
    let _ = f.read_to_string(&mut s);
    s.trim().parse::<u64>().unwrap_or(0) / 1_048_576
}

static WATCH: std::sync::Mutex<std::collections::BTreeMap<i32, Seen>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
/// How far back a rise is measured.
const RISE_SECS: u64 = 3;

/// What a process holds, in MB: resident and swapped out (near the cap a page that still
/// climbs is swapped out as fast as it grows). 0 once it has ended (cheap: one small file).
#[cfg(target_os = "linux")]
fn held_mb(pid: i32) -> u64 {
    fs::read_to_string(format!("/proc/{pid}/status")).map(|s| held_in(&s)).unwrap_or(0)
}
#[cfg(target_os = "linux")]
fn held_in(status: &str) -> u64 {
    status.lines().filter_map(|l| l.strip_prefix("VmRSS:").or_else(|| l.strip_prefix("VmSwap:")))
        .filter_map(|v| v.split_whitespace().next()?.parse::<u64>().ok()).sum::<u64>() / 1024
}
#[cfg(target_os = "macos")]
fn held_mb(_: i32) -> u64 {
    0
}

/// The guard acts when all of this is so: lite is at EDGE_PCT of its cap, the page process
/// has risen by RISE_MB within RISE_SECS, and on a second look LOOK_MS later both still hold
/// and it has climbed by CLIMB_MB more (half the pace of that rise).
const EDGE_PCT: u64 = 92;
const RISE_MB: u64 = 1000;
pub const LOOK_MS: u64 = 150;
pub const CLIMB_MB: u64 = 25;

/// The rise that makes a runaway under this cap. None: the cap is too small for the guard to
/// tell a runaway from a page that only fills up; the kernel ends the page.
pub fn runaway_rise(cap_mb: u64) -> Option<u64> {
    (cap_mb * EDGE_PCT / 100 > RISE_MB).then_some(RISE_MB)
}

/// Is the kernel about to act?
pub fn at_edge(used_mb: u64, cap_mb: u64) -> bool {
    cap_mb > 0 && used_mb * 100 >= cap_mb * EDGE_PCT
}

/// One reading of the page processes `pids` (with their age in ms). Gives those that rose by
/// `rise` MB or more within RISE_SECS: (process, how much, what it holds).
pub fn watch(pids: &[(i32, u64)], rise: Option<u64>) -> Vec<(i32, u64, u64)> {
    let now = std::time::Instant::now();
    let read: Vec<(i32, u64, u64)> = pids.iter().map(|(p, age)| (*p, *age, held_mb(*p))).collect();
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
            peak: 0, at: now, stopped: false, verdict: None, top: high_water(p),
        });
        s.last.push_back((now, mb));
        while s.last.front().map(|f| now.duration_since(f.0).as_secs() >= RISE_SECS).unwrap_or(false) {
            s.last.pop_front();
        }
        s.peak = s.peak.max(mb);
        s.at = now;
        let up = mb.saturating_sub(s.last.iter().map(|x| x.1).min().unwrap_or(mb));
        if rise.map(|r| up >= r).unwrap_or(false) && !s.stopped {
            out.push((p, up, mb));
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

/// How a tab's page process ended.
#[derive(Debug, PartialEq)]
pub struct End {
    /// Its peak in MB; 0 when it was never read.
    pub peak: u64,
    /// The runaway guard ended it.
    pub stopped: bool,
    /// For memory: the guard, WebKit's own limit, or the kernel.
    pub memory: bool,
}

/// Which of the ended processes (process, peak, judged already?) was this tab's: one of its
/// `own`, else the largest that no other tab claims (`others`) and no tab was told of.
fn pick(gone: &[(i32, u64, bool)], own: &[i32], others: &[i32]) -> Option<i32> {
    let big = |v: Vec<&(i32, u64, bool)>| v.into_iter().max_by_key(|x| x.1).map(|x| x.0);
    big(gone.iter().filter(|x| own.contains(&x.0)).collect())
        .or_else(|| big(gone.iter().filter(|x| !x.2 && !others.contains(&x.0)).collect()))
}

/// Judge one ended process. `kills` is the kernel's count of memory kills in lite's group and
/// `seen` how many of them are accounted for. A tab takes one kill, not all of them: two tabs
/// can be killed before the first is dealt with.
fn judge(stopped: bool, verdict: Option<bool>, limit: bool, kills: u64, seen: &std::cell::Cell<u64>) -> bool {
    if stopped || limit {
        return true;
    }
    verdict.unwrap_or_else(|| {
        let one = kills > seen.get();
        if one {
            seen.set(seen.get() + 1);
        }
        one
    })
}

/// A tab's page process has ended; `own` are the processes the tab uses, `others` those of
/// the other tabs, `limit`: WebKit says it passed its memory limit.
pub fn ended(own: &[i32], others: &[i32], limit: bool, kills: u64, seen: &std::cell::Cell<u64>) -> End {
    let mut w = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    let gone: Vec<(i32, u64, bool)> = w.iter().filter(|(p, _)| held_mb(**p) == 0).map(|(p, s)| (*p, s.peak, s.verdict.is_some())).collect();
    let mut s = pick(&gone, own, others).and_then(|p| w.get_mut(&p));
    let (peak, stopped, verdict) = s.as_ref().map(|s| (s.peak, s.stopped, s.verdict)).unwrap_or((0, false, None));
    let memory = judge(stopped, verdict, limit, kills, seen);
    if let Some(s) = s.as_mut() {
        s.verdict = Some(memory);
    }
    // Its process may not be the one lite had on record (a page loaded again gets a new one):
    // the kernel takes the largest, so the largest that is no other tab's counts.
    let peak = could_be(&gone, own, others).iter().filter_map(|p| w.get(p))
        .map(|s| s.peak.max(s.top.as_ref().map(top_mb).unwrap_or(0))).fold(peak, u64::max);
    End { peak, stopped, memory }
}

/// The ended processes that may have been this tab's: its `own`, and any no other tab claims
/// and no tab was told of.
fn could_be(gone: &[(i32, u64, bool)], own: &[i32], others: &[i32]) -> Vec<i32> {
    gone.iter().filter(|g| own.contains(&g.0) || (!g.2 && !others.contains(&g.0))).map(|g| g.0).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn peak_of_a_process_not_on_record() {
        // Loaded again by hand: the record still names the old process (234 MB), and the one
        // the kernel ended reached 1917 MB.
        let gone = [(10, 234, false), (11, 1917, false), (12, 1950, false), (13, 1999, true)];
        assert_eq!(super::pick(&gone, &[10], &[12]), Some(10));
        assert_eq!(super::could_be(&gone, &[10], &[12]), [10, 11]);
    }

    #[test]
    fn rise_for_a_cap() {
        assert_eq!(super::runaway_rise(2048), Some(1000));
        assert_eq!(super::runaway_rise(3000), Some(1000));
        // Too small to tell: the kernel does it.
        assert_eq!(super::runaway_rise(900), None);
        assert_eq!(super::runaway_rise(0), None);
        assert!(super::at_edge(1885, 2048) && !super::at_edge(1880, 2048) && !super::at_edge(5, 0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn held_counts_swap() {
        assert_eq!(super::held_in("Name:\tx\nVmRSS:\t  2048 kB\nRssAnon:\t 9999 kB\nVmSwap:\t  1024 kB\n"), 3);
        assert_eq!(super::held_in("Name:\tx\nState:\tZ (zombie)\n"), 0);
    }

    #[test]
    fn two_tabs_killed_together() {
        let seen = std::cell::Cell::new(3);
        // Two kills before either tab is dealt with: each takes one. A third is a plain crash.
        assert!(super::judge(false, None, false, 5, &seen) && super::judge(false, None, false, 5, &seen));
        assert!(!super::judge(false, None, false, 5, &seen));
        // One ended by the guard leaves the kernel's kill for the other tab.
        assert!(super::judge(true, None, false, 6, &seen) && super::judge(false, None, false, 6, &seen));
        // Two tabs of one process: one kill, the same answer for both.
        assert!(super::judge(false, Some(true), false, 6, &seen) && !super::judge(false, Some(false), false, 7, &seen));
        assert_eq!(seen.get(), 6);
    }

    #[test]
    fn whose_process() {
        let gone = [(10, 400, false), (11, 700, false), (12, 900, true)];
        assert_eq!(super::pick(&gone, &[10], &[11]), Some(10));
        // Its own is not known: never another tab's, nor one already told.
        assert_eq!(super::pick(&gone, &[], &[11]), Some(10));
        assert_eq!(super::pick(&gone, &[12], &[]), Some(12));
        assert_eq!(super::pick(&gone, &[], &[10, 11]), None);
    }
}
