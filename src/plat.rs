//! The few system calls that differ between Linux and macOS (used by lite and litectl).
#![allow(dead_code)]

/// Is process `pid` still there?
#[cfg(target_os = "linux")]
pub fn alive(pid: i64) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(target_os = "macos")]
pub fn alive(pid: i64) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 only asks (EPERM: another user's process); proc_pidinfo fills one
    // local structure, and knows nothing of a process that has ended but whose parent has
    // not collected it yet.
    unsafe {
        if libc::kill(pid as libc::pid_t, 0) != 0 {
            return std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        }
        let mut i: libc::proc_bsdinfo = std::mem::zeroed();
        let n = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, &mut i as *mut _ as *mut libc::c_void, n) > 0
    }
}

/// The folder that holds lite's socket folder, if the system names one. Linux:
/// $XDG_RUNTIME_DIR. macOS: that if set, else $TMPDIR (the user's own, mode 0700), else
/// the same folder as the system names it, so lite and litectl always agree.
#[cfg(target_os = "linux")]
pub fn runtime_base() -> Option<String> {
    std::env::var("XDG_RUNTIME_DIR").ok()
}

#[cfg(target_os = "macos")]
pub fn runtime_base() -> Option<String> {
    let set = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let named = || {
        let mut b = [0u8; 1024];
        // SAFETY: the system writes at most `b.len()` bytes, and says how many it needs.
        let n = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, b.as_mut_ptr() as *mut libc::c_char, b.len()) };
        (n > 1 && n <= b.len()).then(|| String::from_utf8_lossy(&b[..n - 1]).into_owned())
    };
    let d = set("XDG_RUNTIME_DIR").or_else(|| set("TMPDIR")).or_else(named);
    // SAFETY: getuid cannot fail.
    let d = d.unwrap_or_else(|| format!("/tmp/lite-{}", unsafe { libc::getuid() }));
    Some(d.trim_end_matches('/').to_string())
}

/// A pipe whose ends are closed in child processes. True if it was made.
/// # Safety
/// Plain POSIX calls; `unsafe` only because the callers' blocks are.
#[cfg(target_os = "linux")]
pub unsafe fn pipe_cloexec(fds: &mut [i32; 2]) -> bool {
    libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) == 0
}

/// macOS has no pipe2, so there is a moment in which a program started by another thread
/// would get the ends too. Call this only while lite starts no program: main.rs makes its
/// pipes on the main thread before its loop runs (WebKit's processes are started by the
/// system and get none of lite's descriptors).
#[cfg(target_os = "macos")]
pub unsafe fn pipe_cloexec(fds: &mut [i32; 2]) -> bool {
    if libc::pipe(fds.as_mut_ptr()) != 0 {
        return false;
    }
    if fds.iter().any(|fd| libc::fcntl(*fd, libc::F_SETFD, libc::FD_CLOEXEC) == -1) {
        libc::close(fds[0]);
        libc::close(fds[1]);
        return false;
    }
    true
}

/// litectl's child ends when its parent does. Linux asks the kernel (PR_SET_PDEATHSIG);
/// macOS has no such call, so the child watches its parent with a kqueue.
#[cfg(target_os = "macos")]
pub fn end_with_parent() {
    if std::env::var_os("LITE_CTL_CHILD").is_none() {
        return;
    }
    let parent = std::os::unix::process::parent_id() as i32;
    std::thread::spawn(move || {
        // SAFETY: a private kqueue and one event structure on this thread's stack.
        unsafe {
            let q = libc::kqueue();
            let mut ev: libc::kevent = std::mem::zeroed();
            ev.ident = parent as usize;
            ev.filter = libc::EVFILT_PROC;
            ev.flags = libc::EV_ADD | libc::EV_ONESHOT;
            ev.fflags = libc::NOTE_EXIT;
            // The kqueue only says when to look (an event, an interrupted call, an error or
            // a second gone by); what counts is that the parent is no longer the parent.
            // Parent 1 from the start: it had gone before this thread ran.
            let second = libc::timespec { tv_sec: 1, tv_nsec: 0 };
            while parent > 1 && libc::getppid() == parent {
                let mut out: libc::kevent = std::mem::zeroed();
                if q < 0 || libc::kevent(q, &ev, 1, &mut out, 1, &second) != 0 {
                    std::thread::sleep(std::time::Duration::from_millis(if q < 0 { 200 } else { 5 }));
                }
            }
            libc::_exit(143);
        }
    });
}

/// Memory footprint of one process, in bytes.
#[cfg(target_os = "macos")]
pub fn footprint(pid: i32) -> Option<u64> {
    // SAFETY: the kernel fills the structure of the version we name.
    unsafe {
        let mut r: libc::rusage_info_v4 = std::mem::zeroed();
        let ok = libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, &mut r as *mut _ as *mut libc::rusage_info_t);
        (ok == 0).then_some(r.ri_phys_footprint)
    }
}

/// Memory in use on the whole machine (active, wired and compressed pages), in MB.
#[cfg(target_os = "macos")]
pub fn sys_used_mb() -> u64 {
    // SAFETY: the kernel fills the structure; `n` is its size in 32-bit words.
    unsafe {
        let mut s: libc::vm_statistics64 = std::mem::zeroed();
        let mut n = (std::mem::size_of::<libc::vm_statistics64>() / 4) as libc::mach_msg_type_number_t;
        #[allow(deprecated)]
        let host = libc::mach_host_self();
        if libc::host_statistics64(host, libc::HOST_VM_INFO64, &mut s as *mut _ as *mut i32, &mut n) != 0 {
            return 0;
        }
        let pages = s.active_count as u64 + s.wire_count as u64 + s.compressor_page_count as u64;
        pages * libc::sysconf(libc::_SC_PAGESIZE) as u64 / 1_048_576
    }
}

/// WebKit's helper processes that macOS holds this process responsible for (pages, the
/// spare page process, network, graphics). They are started by launchd, not by us, so
/// they are not our children and are found this way.
#[cfg(target_os = "macos")]
pub fn webkit_helpers() -> Vec<i32> {
    extern "C" {
        fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
    }
    let me = std::process::id() as i32;
    let mut all = vec![0i32; 8192];
    // SAFETY: the buffer is ours and its size in bytes is given.
    let n = unsafe { libc::proc_listallpids(all.as_mut_ptr().cast(), (all.len() * 4) as i32) };
    let mut out = vec![];
    for &p in all.iter().take(n.max(0) as usize) {
        if p <= 1 || p == me {
            continue;
        }
        // SAFETY: takes any pid, returns a pid or a negative number.
        if unsafe { responsibility_get_pid_responsible_for_pid(p) } != me {
            continue;
        }
        let mut path = [0u8; 4096];
        // SAFETY: the buffer is ours and its size is given.
        let k = unsafe { libc::proc_pidpath(p, path.as_mut_ptr().cast(), path.len() as u32) };
        if k > 0 && String::from_utf8_lossy(&path[..k as usize]).contains("com.apple.WebKit.") {
            out.push(p);
        }
    }
    out
}

/// Before lite exits on macOS: end WebKit's helpers. They normally go by themselves when
/// lite does, but were seen alive 10 s after quit on a loaded machine.
#[cfg(target_os = "macos")]
pub fn end_webkit_helpers() {
    for p in webkit_helpers() {
        // SAFETY: a signal to a process that was just found to be WebKit's and ours.
        unsafe { libc::kill(p, libc::SIGKILL) };
    }
}
#[cfg(not(target_os = "macos"))]
pub fn end_webkit_helpers() {}
