//! Recognizing processes again later, so that a recorded child is only ever signalled while it
//! is still the same program. Process ids alone are reused.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::io;
use std::mem::{self, MaybeUninit};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;
use serde::{Deserialize, Serialize};

/// `SZOMB` from `<sys/proc.h>`: exited but not yet reaped.
pub(crate) const ZOMBIE: u32 = 5;
const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// More children than a daemon ever has: one helper per account plus a few tools.
const MAX_CHILDREN: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    pub pid: u32,
    /// Microseconds since the Unix epoch.
    pub start_time_us: u64,
    pub executable: PathBuf,
    pub process_group: u32,
}

/// What [`terminate`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Termination {
    /// The process had already exited.
    AlreadyGone,
    /// The pid now belongs to a different program, which was left alone.
    NotOurs,
    /// The process exited after SIGTERM.
    Terminated,
    /// The process had to be killed.
    Killed,
}

impl ProcessIdentity {
    /// The identity of a live process, or `None` when there is none with this pid.
    pub fn of(pid: u32) -> io::Result<Option<Self>> {
        let Ok(raw_pid) = libc::c_int::try_from(pid) else {
            return Ok(None);
        };
        let Some(info) = bsd_info(raw_pid)? else {
            return Ok(None);
        };
        if info.pbi_status == ZOMBIE {
            return Ok(None);
        }
        let Some(executable) = executable_path(raw_pid)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            pid,
            start_time_us: start_time_us(&info),
            executable,
            process_group: info.pbi_pgid,
        }))
    }

    /// Whether `other` is the same process: same pid, start time, and program.
    pub fn is_same_process(&self, other: &Self) -> bool {
        self.pid == other.pid
            && self.start_time_us == other.start_time_us
            && self.executable == other.executable
    }

    fn is_running(&self) -> bool {
        matches!(Self::of(self.pid), Ok(Some(current)) if current.is_same_process(self))
    }

    fn signal(&self, signal: Signal) -> io::Result<()> {
        let pid = Pid::from_raw(self.pid as i32);
        let result = if self.process_group == self.pid {
            killpg(pid, signal)
        } else {
            kill(pid, signal)
        };
        match result {
            Ok(()) | Err(Errno::ESRCH) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

/// Stops a recorded process (its whole group when it leads one): SIGTERM, then SIGKILL after
/// `grace`. Blocks while waiting.
pub fn terminate(recorded: &ProcessIdentity, grace: Duration) -> io::Result<Termination> {
    let Some(current) = ProcessIdentity::of(recorded.pid)? else {
        return Ok(Termination::AlreadyGone);
    };
    if !current.is_same_process(recorded) {
        return Ok(Termination::NotOurs);
    }
    current.signal(Signal::SIGTERM)?;
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if !recorded.is_running() {
            return Ok(Termination::Terminated);
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    current.signal(Signal::SIGKILL)?;
    Ok(Termination::Killed)
}

/// The live (not yet exited) children of `parent`. One that may not be looked at, as those that
/// run as root (`top`, `sudo`), is left out.
pub fn child_processes(parent: u32) -> io::Result<Vec<ProcessIdentity>> {
    Ok(child_pids(parent)?
        .into_iter()
        .filter_map(|pid| ProcessIdentity::of(pid).ok().flatten())
        .collect())
}

/// The numbers of the children of `parent`, those not yet reaped included.
pub(crate) fn child_pids(parent: u32) -> io::Result<Vec<u32>> {
    let Ok(raw_parent) = libc::pid_t::try_from(parent) else {
        return Ok(Vec::new());
    };
    let mut pids: Vec<libc::pid_t> = vec![0; MAX_CHILDREN];
    let size = libc::c_int::try_from(pids.len() * mem::size_of::<libc::pid_t>())
        .map_err(io::Error::other)?;
    // SAFETY: the buffer is valid for `size` bytes and proc_listchildpids writes at most that
    // many; it returns how many pids it wrote.
    let count = unsafe { libc::proc_listchildpids(raw_parent, pids.as_mut_ptr().cast(), size) };
    let Ok(count) = usize::try_from(count) else {
        return Err(io::Error::last_os_error());
    };
    pids.truncate(count.min(MAX_CHILDREN));
    Ok(pids
        .into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .collect())
}

/// When a process started, in microseconds since the Unix epoch.
pub(crate) fn start_time_us(info: &libc::proc_bsdinfo) -> u64 {
    info.pbi_start_tvsec
        .saturating_mul(1_000_000)
        .saturating_add(info.pbi_start_tvusec)
}

pub(crate) fn bsd_info(pid: libc::c_int) -> io::Result<Option<libc::proc_bsdinfo>> {
    let size = mem::size_of::<libc::proc_bsdinfo>();
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    // SAFETY: the buffer is valid for `size` bytes and proc_pidinfo writes at most that many.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size as libc::c_int,
        )
    };
    if written <= 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) | Some(0) => Ok(None),
            _ => Err(error),
        };
    }
    if written as usize != size {
        return Err(io::Error::other("proc_pidinfo returned a short record"));
    }
    // SAFETY: proc_pidinfo filled the whole record, and every bit pattern is a valid value.
    Ok(Some(unsafe { info.assume_init() }))
}

/// The effective and real user ids of a live process, or `None` when there is none.
pub(crate) fn process_users(pid: u32) -> io::Result<Option<(u32, u32)>> {
    let Ok(raw_pid) = libc::c_int::try_from(pid) else {
        return Ok(None);
    };
    Ok(bsd_info(raw_pid)?
        .filter(|info| info.pbi_status != ZOMBIE)
        .map(|info| (info.pbi_uid, info.pbi_ruid)))
}

/// The program file of a live process, as the kernel records it.
pub(crate) fn executable_path_of(pid: u32) -> io::Result<Option<PathBuf>> {
    match libc::c_int::try_from(pid) {
        Ok(raw_pid) => executable_path(raw_pid),
        Err(_) => Ok(None),
    }
}

fn executable_path(pid: libc::c_int) -> io::Result<Option<PathBuf>> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is valid for its full length, which is passed along.
    let len = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if len <= 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) | Some(0) => Ok(None),
            _ => Err(error),
        };
    }
    buffer.truncate(len as usize);
    Ok(Some(PathBuf::from(OsString::from_vec(buffer))))
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;
    use crate::spawn_std_child;

    fn sleeper() -> std::process::Child {
        spawn_std_child(Command::new("/bin/sleep").arg("30")).unwrap()
    }

    #[test]
    fn identifies_the_current_process() {
        let me = ProcessIdentity::of(std::process::id()).unwrap().unwrap();
        assert_eq!(me.executable, std::env::current_exe().unwrap());
        assert!(me.start_time_us > 0);
        assert!(me.is_same_process(&ProcessIdentity::of(std::process::id()).unwrap().unwrap()));
    }

    #[test]
    fn lists_live_children_only() {
        let mut first = sleeper();
        let mut second = sleeper();
        let children = child_processes(std::process::id()).unwrap();
        for child in [&first, &second] {
            let found = children.iter().find(|found| found.pid == child.id());
            assert_eq!(
                found.map(|found| found.executable.as_path()),
                Some(std::path::Path::new("/bin/sleep"))
            );
        }
        first.kill().unwrap();
        first.wait().unwrap();
        let children = child_processes(std::process::id()).unwrap();
        assert!(!children.iter().any(|found| found.pid == first.id()));
        assert!(children.iter().any(|found| found.pid == second.id()));
        second.kill().unwrap();
        second.wait().unwrap();
    }

    #[test]
    fn a_child_that_may_not_be_looked_at_hides_no_other() {
        let mut as_root = Command::new("/usr/bin/top");
        as_root
            .args(["-l", "0", "-s", "3600"])
            .stdout(Stdio::null());
        let mut as_root = spawn_std_child(&mut as_root).unwrap();
        let mut plain = sleeper();
        let is_refused = ProcessIdentity::of(as_root.id()).is_err();
        let children = child_processes(std::process::id());
        for child in [&mut as_root, &mut plain] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        assert!(is_refused, "top runs as root");
        assert!(
            children
                .unwrap()
                .iter()
                .any(|found| found.pid == plain.id())
        );
    }

    #[test]
    fn missing_processes_have_no_identity() {
        assert_eq!(ProcessIdentity::of(999_999_999).unwrap(), None);
    }

    #[test]
    fn terminates_a_recorded_process_but_not_an_impostor() {
        let mut child = sleeper();
        let recorded = ProcessIdentity::of(child.id()).unwrap().unwrap();

        let impostor = ProcessIdentity {
            start_time_us: recorded.start_time_us - 1,
            ..recorded.clone()
        };
        assert_eq!(
            terminate(&impostor, Duration::ZERO).unwrap(),
            Termination::NotOurs
        );

        let outcome = terminate(&recorded, Duration::from_secs(3));
        child.wait().unwrap();
        assert!(matches!(
            outcome.unwrap(),
            Termination::Terminated | Termination::Killed
        ));
        assert_eq!(
            terminate(&recorded, Duration::ZERO).unwrap(),
            Termination::AlreadyGone
        );
    }
}
