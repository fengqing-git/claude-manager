//! What a recorded process costs this Mac right now, as Activity Monitor counts it: the
//! processor time it used so far and its physical footprint.
#![allow(unsafe_code)]

use std::io;
use std::mem::MaybeUninit;
use std::sync::OnceLock;
use std::time::Duration;

use crate::ProcessIdentity;

/// One reading of a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessUsage {
    /// User and system time it used since it started, on all its threads.
    pub cpu_time: Duration,
    /// Its physical footprint in bytes, Activity Monitor's "Memory".
    pub memory: u64,
}

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
}

/// The reading of `identity`; `None` once it exited or its pid belongs to another program.
pub fn process_usage(identity: &ProcessIdentity) -> io::Result<Option<ProcessUsage>> {
    let Some(pid) = libc::pid_t::try_from(identity.pid)
        .ok()
        .filter(|pid| *pid > 0)
    else {
        return Ok(None);
    };
    let mut usage = MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: `usage` is valid for writes of one `rusage_info_v4`, the record the V4 flavor fills.
    let result =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, usage.as_mut_ptr().cast()) };
    if result != 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(None),
            _ => Err(error),
        };
    }
    // SAFETY: the record started zeroed and the call filled it in; every bit pattern is valid.
    let usage = unsafe { usage.assume_init() };
    // Checked after reading: a pid that changed hands before the read fails here too.
    let is_same =
        ProcessIdentity::of(identity.pid)?.is_some_and(|current| current.is_same_process(identity));
    if !is_same {
        return Ok(None);
    }
    // Apple Silicon counts these in Mach time units, not nanoseconds.
    let ticks = usage.ri_user_time.saturating_add(usage.ri_system_time);
    Ok(Some(ProcessUsage {
        cpu_time: mach_duration(ticks, timebase()?),
        memory: usage.ri_phys_footprint,
    }))
}

fn timebase() -> io::Result<(u32, u32)> {
    static TIMEBASE: OnceLock<(u32, u32)> = OnceLock::new();
    if let Some(timebase) = TIMEBASE.get() {
        return Ok(*timebase);
    }
    let mut info = Timebase { numer: 0, denom: 0 };
    // SAFETY: `info` is a valid, writable `mach_timebase_info_data_t`.
    let result = unsafe { mach_timebase_info(&raw mut info) };
    if result != 0 || info.numer == 0 || info.denom == 0 {
        return Err(io::Error::other("mach_timebase_info failed"));
    }
    Ok(*TIMEBASE.get_or_init(|| (info.numer, info.denom)))
}

fn mach_duration(ticks: u64, (numer, denom): (u32, u32)) -> Duration {
    let nanos = u128::from(ticks) * u128::from(numer) / u128::from(denom.max(1));
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use std::process::{Child, Command, Stdio};
    use std::time::Instant;

    use super::*;

    #[test]
    fn mach_time_converts_with_the_timebase() {
        // Apple Silicon: 24 MHz ticks.
        assert_eq!(mach_duration(24_000_000, (125, 3)), Duration::from_secs(1));
        assert_eq!(mach_duration(1_500, (1, 1)), Duration::from_nanos(1_500));
        assert_eq!(
            mach_duration(u64::MAX, (125, 3)),
            Duration::from_nanos(u64::MAX)
        );
    }

    /// Ends `child` and says how much processor time the kernel counted for it in all.
    fn ended(mut child: Child) -> Duration {
        child.kill().unwrap();
        let pid = libc::pid_t::try_from(child.id()).unwrap();
        let mut usage = MaybeUninit::<libc::rusage>::zeroed();
        // SAFETY: our own child, not waited for yet; `usage` is valid for writes of one record.
        let reaped = unsafe { libc::wait4(pid, std::ptr::null_mut(), 0, usage.as_mut_ptr()) };
        assert_eq!(reaped, pid);
        // SAFETY: the record started zeroed and the call filled it in.
        let usage = unsafe { usage.assume_init() };
        [usage.ru_utime, usage.ru_stime]
            .into_iter()
            .map(|time| {
                Duration::from_secs(time.tv_sec.unsigned_abs())
                    + Duration::from_micros(time.tv_usec.unsigned_abs().into())
            })
            .sum()
    }

    #[test]
    fn a_busy_child_uses_about_the_time_it_ran() {
        let child = crate::spawn_std_child(
            Command::new("/usr/bin/yes")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .unwrap();
        let identity = ProcessIdentity::of(child.id()).unwrap().unwrap();
        let started = Instant::now();
        let (usage, asked) = loop {
            let asked = Instant::now();
            let usage = process_usage(&identity).unwrap().unwrap();
            if usage.cpu_time >= Duration::from_millis(100) {
                break (usage, asked);
            }
            assert!(started.elapsed() < Duration::from_secs(60), "{usage:?}");
            std::thread::sleep(Duration::from_millis(10));
        };
        let total = ended(child);
        // However little a loaded Mac lets it run: since the reading it used no more than the
        // time that passed, but for what the kernel had not counted yet.
        let since = asked.elapsed() + Duration::from_millis(50);
        let rounding = Duration::from_micros(2);
        assert!(
            usage.cpu_time <= total + rounding && total <= usage.cpu_time + since,
            "{:?} read, {total:?} in all, {since:?} later",
            usage.cpu_time
        );
        assert!(usage.memory > 0);
        assert_eq!(process_usage(&identity).unwrap(), None);
    }

    #[test]
    fn a_process_that_is_not_the_recorded_one_has_no_reading() {
        let me = ProcessIdentity::of(std::process::id()).unwrap().unwrap();
        assert!(process_usage(&me).unwrap().unwrap().memory > 0);
        let impostor = ProcessIdentity {
            start_time_us: me.start_time_us - 1,
            ..me.clone()
        };
        assert_eq!(process_usage(&impostor).unwrap(), None);
        let nobody = ProcessIdentity { pid: 0, ..me };
        assert_eq!(process_usage(&nobody).unwrap(), None);
    }
}
