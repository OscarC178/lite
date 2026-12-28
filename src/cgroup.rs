//! cgroup v2 helpers: place, freeze, reclaim, kill.
//!
//! Layout inside lite's own delegated cgroup (made by run.sh's transient service):
//!
//! ```text
//! lite-<n>.service/          <- "root": everything lite owns, killed as one by systemd
//!   main/                    <- the UI process, network process and anything not a tab
//!   t1/ t2/ ...              <- one per tab: that tab's web process (and its sandbox wrapper)
//! ```
//!
//! cgroup v2 rule that drives the design: memory is charged to the cgroup a page was
//! allocated in, and moving a process later does NOT move its old charges. So a tab's
//! web process must be *born* in the tab cgroup. We do that by moving the UI process
//! into the tab cgroup just before WebKit spawns the web process, then moving it back
//! (see `Cg::enter` / `Cg::leave` and the A1 spike in src/bin/spike_a1.rs).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const CG_MOUNT: &str = "/sys/fs/cgroup";

/// Read a small cgroup or proc file, trimmed. Empty string on error.
pub fn read(p: &Path) -> String {
    fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn write(p: &Path, v: &str) -> io::Result<()> {
    fs::write(p, v)
}

/// Process name from /proc/<pid>/comm ("" if the process has gone).
pub fn comm(pid: i32) -> String {
    read(Path::new(&format!("/proc/{pid}/comm")))
}

/// Is the group called `name` lite's own? A name that starts with `lite` or `run-`, or
/// exactly the unit run.sh says it started (LITE_CG_UNIT). Before, a unit with any other
/// name (LITE_UNIT=scorecard-lite) ran with no tab groups at all: old page processes
/// were never ended and an agent's twelve tasks left nine of them alive.
fn ours(name: &str, unit: Option<&str>) -> bool {
    name.starts_with("lite") || name.starts_with("run-") || unit.map(|u| !u.is_empty() && name.trim_end_matches(".service") == u.trim_end_matches(".service")).unwrap_or(false)
}

/// Lite's cgroup tree. `None` from `setup` means we are not in a delegated cgroup
/// (started without run.sh); the app then runs with awake and asleep tabs only.
#[derive(Clone, Debug)]
pub struct Cg {
    pub root: PathBuf,
}

impl Cg {
    /// Find our own cgroup, move ourselves into `main/`, turn on the memory controller
    /// for children, and sweep away tab cgroups left by an earlier crashed run.
    pub fn setup() -> io::Result<Cg> {
        if std::env::var("LITE_CG_DISABLE").as_deref() == Ok("1") {
            return Err(io::Error::other("disabled by LITE_CG_DISABLE=1"));
        }
        let own = fs::read_to_string("/proc/self/cgroup")?;
        let rel = own
            .lines()
            .find_map(|l| l.strip_prefix("0::"))
            .ok_or_else(|| io::Error::other("no cgroup v2 line"))?
            .trim()
            .to_string();
        let mut root = PathBuf::from(format!("{CG_MOUNT}{rel}"));
        // If we were restarted while already in main/, the root is its parent.
        if root.file_name().map(|n| n == "main").unwrap_or(false) {
            root = root.parent().unwrap().to_path_buf();
        }
        let cg = Cg { root };
        // Refuse anything that is not clearly a lite service or a test scope: we must
        // never start reshaping some other cgroup (for example the terminal's scope).
        let name = cg.root.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !(ours(name, std::env::var("LITE_CG_UNIT").ok().as_deref()) || std::env::var("LITE_CG_ANY").is_ok()) {
            return Err(io::Error::other(format!("not a lite cgroup: {name}")));
        }
        let main = cg.main();
        if !main.exists() {
            fs::create_dir(&main)?;
        }
        // Move every process in the root into main/ (a cgroup with children may not
        // hold processes itself in cgroup v2).
        for pid in cg.procs(&cg.root) {
            let _ = write(&main.join("cgroup.procs"), &pid.to_string());
        }
        cg.enter(&main)?;
        // Memory controller for children; needs Delegate=yes. Errors are fatal for
        // freezing+reclaim, so report them.
        if let Err(e) = write(&cg.root.join("cgroup.subtree_control"), "+memory") {
            // cloud: LITE_CG_NOMEM=on (off by default) goes on without the memory
            // controller, for hosts whose cgroup v2 tree has none (memory still on
            // cgroup v1). Tab groups are made and killed as usual; the container
            // memory figure reads 0 and memory.reclaim does nothing.
            if std::env::var("LITE_CG_NOMEM").as_deref() != Ok("on") {
                return Err(e);
            }
            eprintln!("lite: cgroup: no memory controller ({e}); LITE_CG_NOMEM=on: tab groups are still made; memory figures from the cgroup read 0");
        }
        cg.sweep_old();
        Ok(cg)
    }

    pub fn main(&self) -> PathBuf {
        self.root.join("main")
    }

    pub fn tab_dir(&self, id: u32) -> PathBuf {
        self.root.join(format!("t{id}"))
    }

    /// Kill and remove tab cgroups left over from an earlier run in this same cgroup.
    pub fn sweep_old(&self) -> usize {
        let mut n = 0;
        if let Ok(rd) = fs::read_dir(&self.root) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('t') && e.path().is_dir() {
                    self.kill(&e.path());
                    let _ = self.remove(&e.path());
                    n += 1;
                }
            }
        }
        n
    }

    /// Make (or reuse) the cgroup for tab `id`.
    pub fn make_tab(&self, id: u32) -> io::Result<PathBuf> {
        let p = self.tab_dir(id);
        if !p.exists() {
            fs::create_dir(&p)?;
        }
        Ok(p)
    }

    /// Move the UI process (all its threads) into `dir`.
    pub fn enter(&self, dir: &Path) -> io::Result<()> {
        // prod9 (LITE_ENTER_THAW): never step into a frozen group. A tab frozen while
        // hidden whose web process then died (crash, kernel kill) keeps its group frozen;
        // reloading it placed the UI process there and froze lite itself (every thread in
        // do_freezer_trap, no reply ever; test_prod9_abort, on prod8 too). Thaw first.
        if !matches!(std::env::var("LITE_ENTER_THAW").as_deref(), Ok("off")) && (self.is_frozen(dir) || read(&dir.join("cgroup.freeze")).trim() == "1") {
            let _ = self.freeze(dir, false);
            let t0 = std::time::Instant::now();
            while self.is_frozen(dir) && t0.elapsed() < std::time::Duration::from_millis(500) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if self.is_frozen(dir) {
                return Err(io::Error::other("tab group still frozen; not entered"));
            }
        }
        write(&dir.join("cgroup.procs"), &std::process::id().to_string())
    }

    /// Move the UI process back to main/.
    pub fn leave(&self) -> io::Result<()> {
        self.enter(&self.main())
    }

    /// Process IDs in one cgroup (not its children).
    pub fn procs(&self, dir: &Path) -> Vec<i32> {
        read(&dir.join("cgroup.procs"))
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    }

    /// The cgroup of lite's tree that process `pid` is in now.
    pub fn dir_of(&self, pid: i32) -> Option<PathBuf> {
        let s = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
        let rel = s.lines().find_map(|l| l.strip_prefix("0::"))?.trim().to_string();
        let d = PathBuf::from(format!("{CG_MOUNT}{rel}"));
        d.starts_with(&self.root).then_some(d)
    }

    /// Every process in lite's whole tree (main/ and all tabs).
    pub fn all_procs(&self) -> Vec<i32> {
        let mut v = self.procs(&self.root);
        if let Ok(rd) = fs::read_dir(&self.root) {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    v.extend(self.procs(&e.path()));
                }
            }
        }
        v
    }

    /// Move one process somewhere else (used to push non-tab helpers back to main/).
    pub fn move_pid(&self, pid: i32, dir: &Path) -> io::Result<()> {
        write(&dir.join("cgroup.procs"), &pid.to_string())
    }

    pub fn freeze(&self, dir: &Path, on: bool) -> io::Result<()> {
        write(&dir.join("cgroup.freeze"), if on { "1" } else { "0" })
    }

    /// True when the kernel reports every process in `dir` frozen ("frozen 1").
    pub fn is_frozen(&self, dir: &Path) -> bool {
        read(&dir.join("cgroup.events")).lines().any(|l| l.trim() == "frozen 1")
    }

    /// Ask the kernel to push `bytes` of this cgroup's memory out (to zram).
    /// "Could not reclaim that much" (EAGAIN) is normal and ignored.
    /// Slow (tens to hundreds of ms): call it off the UI thread.
    pub fn reclaim(dir: &Path, bytes: u64) -> io::Result<()> {
        match write(&dir.join("memory.reclaim"), &bytes.to_string()) {
            Err(e) if e.raw_os_error() == Some(libc::EAGAIN) => Ok(()),
            r => r,
        }
    }

    /// Kill every process in `dir` (works on frozen processes too).
    pub fn kill(&self, dir: &Path) {
        // Safety: never kill a cgroup that currently holds the UI process itself
        // (it can be there briefly while a web process is being placed).
        if self.procs(dir).contains(&(std::process::id() as i32)) {
            let _ = self.leave();
        }
        // prod9 (LITE_KILL_SELF_CHECK): cgroup.kill kills the group AND every group under
        // it, with SIGKILL and no kernel log line. Check where lite itself really is, from
        // /proc/self/cgroup (not from a cgroup.procs read that can come back empty), and
        // never write cgroup.kill on a group that holds it or one of its parents.
        if !matches!(std::env::var("LITE_KILL_SELF_CHECK").as_deref(), Ok("off")) {
            let me = std::process::id() as i32;
            let inside = |d: &Path| self.dir_of(me).map(|m| m.starts_with(d)).unwrap_or(false);
            if inside(dir) {
                let _ = self.leave();
                if inside(dir) {
                    eprintln!("lite: kill of {} refused: lite itself is in it (could not leave)", dir.display());
                    return;
                }
                eprintln!("lite: kill of {}: lite itself was in it; left first", dir.display());
            }
        }
        let _ = self.freeze(dir, false);
        let _ = write(&dir.join("cgroup.kill"), "1");
    }

    /// Remove an empty tab cgroup, retrying briefly while killed processes exit.
    pub fn remove(&self, dir: &Path) -> io::Result<()> {
        // Round 9 (LITE_REMOVE_RECLAIM=on, default off; ledger 192): a removed group's
        // leftover charge (file cache its processes read) moves up to the container,
        // where no part of lite owns it. Ask the kernel to reclaim it first.
        if std::env::var("LITE_REMOVE_RECLAIM").as_deref() == Ok("on") {
            let b = Self::mem_current(dir);
            if b > 0 {
                let _ = Self::reclaim(dir, b);
            }
        }
        let mut last = Ok(());
        for _ in 0..20 {
            last = fs::remove_dir(dir);
            if last.is_ok() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        last
    }

    /// Round 9 (ledger 192): memory charged to the container itself and not to any of
    /// its groups (bytes), and how many removed groups the kernel still keeps.
    pub fn top_gap(&self) -> (u64, u64) {
        let top = Self::mem_current(&self.root);
        let mut kids = 0u64;
        if let Ok(rd) = fs::read_dir(&self.root) {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    kids += Self::mem_current(&e.path());
                }
            }
        }
        let dying = read(&self.root.join("cgroup.stat"))
            .lines()
            .find_map(|l| l.strip_prefix("nr_dying_descendants ").and_then(|v| v.trim().parse().ok()))
            .unwrap_or(0);
        (top.saturating_sub(kids), dying)
    }

    pub fn mem_current(dir: &Path) -> u64 {
        read(&dir.join("memory.current")).parse().unwrap_or(0)
    }

    pub fn swap_current(dir: &Path) -> u64 {
        read(&dir.join("memory.swap.current")).parse().unwrap_or(0)
    }

    /// Selected lines of memory.stat as (key, bytes).
    pub fn mem_stat(dir: &Path, keys: &[&str]) -> Vec<(String, u64)> {
        let s = read(&dir.join("memory.stat"));
        keys.iter()
            .map(|k| {
                let v = s
                    .lines()
                    .find_map(|l| l.strip_prefix(&format!("{k} ")))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                (k.to_string(), v)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn own_group() {
        assert!(super::ours("lite-123.service", None));
        assert!(!super::ours("scorecard-lite.service", None));
        assert!(super::ours("scorecard-lite.service", Some("scorecard-lite")));
        assert!(!super::ours("app-terminal.scope", Some("scorecard-lite")));
        assert!(!super::ours("app-terminal.scope", Some("")));
    }
}
