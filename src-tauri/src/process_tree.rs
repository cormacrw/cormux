//! The processes a CLI started, wherever they've gone since.
//!
//! Claude Code runs each shell command `detached`, in a session and process group of its own, so
//! signalling the CLI's group misses them: a dev server or test run an agent started would
//! outlive its thread. They're found by walking the CLI's descendants instead, and each is
//! signalled along with the group it leads.
//!
//! The walk asks the kernel for each process's children (`proc_listchildpids`) rather than
//! reading every process on the machine, so it costs a few calls per descendant, not a few per
//! process running.

use std::collections::HashSet;

/// A process, told apart from a later one that reuses its pid by when it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Member {
    pid: u32,
    started: u64,
}

/// Everything below some roots, not the roots themselves.
#[derive(Debug, Default)]
pub struct Family {
    members: HashSet<Member>,
}

impl Family {
    /// Taken before the roots are signalled: once a parent exits, its children are handed to
    /// launchd and the trail to them is lost.
    pub fn of(roots: &[u32]) -> Self {
        let mut family = Self::default();
        family.add_descendants(roots);
        family
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Signals every member still alive, and the group each leads. Children a member started
    /// since the family was taken join it first, so a shell that forked again goes too.
    pub fn signal(&mut self, signal: i32) {
        if self.members.is_empty() {
            return;
        }
        let alive: Vec<u32> = self
            .members
            .iter()
            .filter(|member| started_at(member.pid) == Some(member.started))
            .map(|member| member.pid)
            .collect();
        self.add_descendants(&alive);
        for member in &self.members {
            match started_at(member.pid) {
                Some(started) if started == member.started => {
                    signal_member(member.pid, signal, true);
                }
                // The pid is someone else's now.
                Some(_) => {}
                None => signal_member(member.pid, signal, false),
            }
        }
    }

    fn add_descendants(&mut self, roots: &[u32]) {
        for pid in descendants(roots) {
            if let Some(started) = started_at(pid) {
                self.members.insert(Member { pid, started });
            }
        }
    }
}

/// Every process below `roots`, not the roots themselves, parents before their children.
pub fn descendants(roots: &[u32]) -> Vec<u32> {
    let mut seen: HashSet<u32> = roots.iter().copied().collect();
    let mut stack = roots.to_vec();
    let mut found = Vec::new();
    while let Some(pid) = stack.pop() {
        for child in children(pid) {
            if seen.insert(child) {
                found.push(child);
                stack.push(child);
            }
        }
    }
    found
}

/// `pid`'s children now.
fn children(pid: u32) -> Vec<u32> {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return Vec::new();
    };
    // pid 0 would list every process the kernel started.
    if pid <= 0 {
        return Vec::new();
    }
    // Room for a few more than there were a moment ago; a fuller buffer asks again, bigger.
    let mut room = 16usize;
    loop {
        let mut pids: Vec<libc::pid_t> = vec![0; room];
        let bytes = libc::c_int::try_from(room * std::mem::size_of::<libc::pid_t>())
            .unwrap_or(libc::c_int::MAX);
        // SAFETY: the buffer is `bytes` long and lives for the call.
        let count = unsafe { libc::proc_listchildpids(pid, pids.as_mut_ptr().cast(), bytes) };
        let Ok(count) = usize::try_from(count) else {
            return Vec::new();
        };
        if count >= room && room < 1 << 16 {
            room *= 4;
            continue;
        }
        pids.truncate(count.min(room));
        return pids
            .into_iter()
            .filter_map(|child| u32::try_from(child).ok())
            .filter(|child| *child > 0)
            .collect();
    }
}

/// When `pid` started, in seconds since the epoch, or `None` when there's no such process.
fn started_at(pid: u32) -> Option<u64> {
    let info: libc::proc_bsdinfo = pid_info(pid, libc::PROC_PIDTBSDINFO)?;
    Some(info.pbi_start_tvsec)
}

/// `pid`'s resident memory in bytes, as Activity Monitor's "Real Memory" counts it. `None` for a
/// process that's gone or isn't ours to look at.
pub fn resident_bytes(pid: u32) -> Option<u64> {
    let info: libc::proc_taskinfo = pid_info(pid, libc::PROC_PIDTASKINFO)?;
    Some(info.pti_resident_size)
}

/// `proc_pidinfo` of `flavor`, whose answer is a `T`.
fn pid_info<T>(pid: u32, flavor: libc::c_int) -> Option<T> {
    let pid = libc::c_int::try_from(pid).ok()?;
    let size = libc::c_int::try_from(std::mem::size_of::<T>()).ok()?;
    let mut info = std::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: the buffer is `size` bytes, as big as the `T` the flavor fills.
    let written = unsafe { libc::proc_pidinfo(pid, flavor, 0, info.as_mut_ptr().cast(), size) };
    // SAFETY: the kernel filled it whole, and the structs it fills are plain data.
    (written == size).then(|| unsafe { info.assume_init() })
}

/// Signals the group `pid` leads, and the process itself while it's `alive`. A member that has
/// exited is still signalled by group: what it left running there keeps the group id reserved, so
/// `killpg` can only reach those. Its pid may be someone else's by now, so it's left alone.
fn signal_member(pid: u32, signal: i32, alive: bool) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    // 0 and 1 would signal our own group or every process.
    if pid <= 1 {
        return;
    }
    // SAFETY: killpg and kill take plain integers and have no memory-safety preconditions.
    unsafe {
        libc::killpg(pid, signal);
        if alive {
            libc::kill(pid, signal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    fn alive(pid: u32) -> bool {
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
            true,
            ProcessRefreshKind::nothing(),
        );
        // A killed child of an exited parent is reaped by init; until then it's a zombie.
        system
            .process(Pid::from_u32(pid))
            .is_some_and(|process| process.status() != sysinfo::ProcessStatus::Zombie)
    }

    fn wait_gone(pid: u32) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if !alive(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Bug: a dev server an agent started outlived its deleted thread, because the CLI starts
    /// each command in a session of its own, out of reach of a signal to the CLI's group.
    #[test]
    fn a_detached_grandchild_goes_with_the_family() {
        use std::os::unix::process::CommandExt;
        let mut parent = Command::new("python3")
            .args([
                "-c",
                "import subprocess, sys, time\n\
                 child = subprocess.Popen(['sleep', '60'], start_new_session=True)\n\
                 print(child.pid, flush=True)\n\
                 time.sleep(60)",
            ])
            .process_group(0)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(parent.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let detached: u32 = line.trim().parse().unwrap();

        let mut family = Family::of(&[parent.id()]);
        // SAFETY: killpg takes plain integers and has no memory-safety preconditions.
        unsafe { libc::killpg(parent.id() as i32, libc::SIGKILL) };
        let _ = parent.wait();
        assert!(
            alive(detached),
            "out of the parent's group, so it survives that"
        );

        family.signal(libc::SIGKILL);
        assert!(wait_gone(detached), "the family signal reaches it");
    }

    #[test]
    fn a_process_with_no_children_has_no_family() {
        let mut lone = Command::new("sleep").arg("60").spawn().unwrap();
        assert!(Family::of(&[lone.id()]).is_empty());
        let _ = lone.kill();
        let _ = lone.wait();
    }

    /// The kernel walk finds the same tree, start times and memory as a full `sysinfo` scan of
    /// every process, which it replaced.
    #[test]
    fn the_walk_matches_a_scan_of_every_process() {
        // A shell with a child that has a child of its own, all asleep.
        let mut shell = Command::new("/bin/sh")
            .args(["-c", "/bin/sh -c 'sleep 30 & wait' & sleep 30 & wait"])
            .spawn()
            .unwrap();
        let root = shell.id();
        let deadline = Instant::now() + Duration::from_secs(5);
        while descendants(&[root]).len() < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }

        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        let mut children = HashMap::<u32, Vec<u32>>::new();
        for (pid, process) in system.processes() {
            if let Some(parent) = process.parent() {
                children
                    .entry(parent.as_u32())
                    .or_default()
                    .push(pid.as_u32());
            }
        }
        let mut scanned = Vec::new();
        let mut stack = vec![root];
        while let Some(pid) = stack.pop() {
            for &child in children.get(&pid).into_iter().flatten() {
                scanned.push(child);
                stack.push(child);
            }
        }

        let mut walked = descendants(&[root]);
        walked.sort_unstable();
        scanned.sort_unstable();
        let mut family = Family::of(&[root]);
        let mut stop = move || {
            family.signal(libc::SIGKILL);
            let _ = shell.kill();
            let _ = shell.wait();
        };
        assert_eq!(walked.len(), 3, "{walked:?}");
        assert_eq!(walked, scanned);
        for pid in walked.iter().copied().chain([root, std::process::id()]) {
            let Some(process) = system.process(Pid::from_u32(pid)) else {
                continue;
            };
            assert_eq!(started_at(pid), Some(process.start_time()), "{pid}");
            let (walked, scanned) = (resident_bytes(pid).unwrap(), process.memory());
            // Resident memory moves between the two reads by a few pages at most.
            assert!(
                walked.abs_diff(scanned) <= 4 * 1024 * 1024,
                "{pid}: {walked} vs {scanned}"
            );
        }
        stop();
    }

    #[test]
    fn nothing_is_found_below_a_pid_that_is_not_there() {
        assert!(descendants(&[0]).is_empty());
        assert!(descendants(&[u32::MAX]).is_empty());
        assert_eq!(started_at(u32::MAX), None);
        assert_eq!(resident_bytes(u32::MAX), None);
    }
}
