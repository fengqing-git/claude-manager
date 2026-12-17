use crate::windows::jobs;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, BorrowedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
};

/// The OS command interpreter, without consulting PATH, COMSPEC or the current folder.
#[allow(unsafe_code)]
pub fn command_prompt() -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 260];
    loop {
        // SAFETY: buffer provides the advertised writable UTF-16 units.
        let length =
            unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < buffer.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buffer[..length])).join("cmd.exe"));
        }
        if length > 32768 {
            return Err(io::Error::other("the system directory path is too long"));
        }
        buffer.resize(length + 1, 0);
    }
}

#[allow(clippy::disallowed_methods)] // Suspended creation assigns the job before any child code.
pub fn spawn_std_child(command: &mut Command) -> io::Result<Child> {
    let _guard = crate::windows::inheritance::guard()?;
    command.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    let mut child = command.spawn()?;
    if let Err(error) = jobs::attach(child.as_raw_handle(), child.id()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok(child)
}

/// Starts another program of the app's own, which ends by itself when its standard input does.
/// It is in no job: what it opens in turn, such as a browser, would end with that.
#[allow(clippy::disallowed_methods)] // Only its standard streams are inherited, under the guard.
pub fn spawn_own_program(command: &mut Command) -> io::Result<Child> {
    let _guard = crate::windows::inheritance::guard()?;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP).spawn()
}

#[allow(clippy::disallowed_methods)] // Suspended creation plus a kill-on-close job and kill_on_drop.
pub fn spawn_child(command: &mut tokio::process::Command) -> io::Result<tokio::process::Child> {
    let _guard = crate::windows::inheritance::guard()?;
    command
        .as_std_mut()
        .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    command.kill_on_drop(true);
    let mut child = command.spawn()?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("spawned child has no process ID"))?;
    let handle = child
        .raw_handle()
        .ok_or_else(|| io::Error::other("spawned child has no process handle"))?;
    if let Err(error) = jobs::attach(handle, pid) {
        let _ = child.start_kill();
        return Err(error);
    }
    Ok(child)
}

/// [`spawn_child`] for a program that may start processes outside its job
/// (`CREATE_BREAKAWAY_FROM_JOB`), such as applications meant to outlive it.
#[allow(clippy::disallowed_methods)] // Suspended creation plus a kill-on-close job and kill_on_drop.
pub fn spawn_child_allowing_breakaway(
    command: &mut tokio::process::Command,
) -> io::Result<tokio::process::Child> {
    let _guard = crate::windows::inheritance::guard()?;
    command
        .as_std_mut()
        .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    command.kill_on_drop(true);
    let mut child = command.spawn()?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("spawned child has no process ID"))?;
    let handle = child
        .raw_handle()
        .ok_or_else(|| io::Error::other("spawned child has no process handle"))?;
    if let Err(error) = jobs::attach_with(handle, pid, true) {
        let _ = child.start_kill();
        return Err(error);
    }
    Ok(child)
}

/// [`spawn_std_child`] for a visible program that also inherits exactly `inherited`, which are
/// only inheritable while the spawn lock is held. Its crashes end it without error reporting.
#[allow(clippy::disallowed_methods, unsafe_code)] // Suspended creation assigns the job first.
pub fn spawn_std_child_with_handles(
    command: &mut Command,
    inherited: &[BorrowedHandle<'_>],
) -> io::Result<Child> {
    let _guard = crate::windows::inheritance::guard()?;
    let set_inheritable = |value: u32| -> io::Result<()> {
        for handle in inherited {
            // SAFETY: each handle is borrowed live for this call.
            if unsafe { SetHandleInformation(handle.as_raw_handle(), HANDLE_FLAG_INHERIT, value) }
                == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    };
    set_inheritable(HANDLE_FLAG_INHERIT)?;
    command.creation_flags(CREATE_SUSPENDED);
    let spawned = command.spawn();
    let sealed = set_inheritable(0);
    let mut child = spawned?;
    let attached =
        sealed.and_then(|()| jobs::attach_silent_crashes(child.as_raw_handle(), child.id()));
    if let Err(error) = attached {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok(child)
}

/// Ends the process started by [`spawn_std_child_with_handles`] and everything it started.
pub fn terminate_child_job(pid: u32) {
    jobs::terminate(pid);
}

pub fn std_child_output(command: &mut Command) -> io::Result<Output> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    spawn_std_child(command)?.wait_with_output()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suspended_job_child_resumes_and_reports_its_status() {
        let status = spawn_std_child(Command::new("cmd.exe").args(["/d", "/c", "exit 7"]))
            .unwrap()
            .wait()
            .unwrap();
        assert_eq!(status.code(), Some(7));
    }
    #[tokio::test]
    async fn asynchronous_job_child_resumes_and_reports_its_status() {
        let status =
            spawn_child(tokio::process::Command::new("cmd.exe").args(["/d", "/c", "exit 9"]))
                .unwrap()
                .wait()
                .await
                .unwrap();
        assert_eq!(status.code(), Some(9));
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;
    use crate::ProcessIdentity;
    use std::time::Duration;

    #[test]
    #[ignore = "helper process used by dropping_a_child_terminates_its_descendants"]
    #[allow(clippy::disallowed_methods)] // The nested raw spawn verifies inherited job containment.
    fn job_wait_helper() {
        let Some(mode) = std::env::var_os("WINDOWS_JOB_TEST") else {
            return;
        };
        if mode == "parent" {
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "child::cancellation_tests::job_wait_helper",
                    "--ignored",
                ])
                .env("WINDOWS_JOB_TEST", "leaf")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            println!("JOB_CHILD_PID={}", child.id());
            drop(child);
        }
        loop {
            std::thread::park_timeout(Duration::from_secs(30));
        }
    }

    #[tokio::test]
    async fn dropping_a_child_terminates_its_descendants() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
        let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "child::cancellation_tests::job_wait_helper",
                "--ignored",
                "--nocapture",
            ])
            .env("WINDOWS_JOB_TEST", "parent")
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = spawn_child(&mut command).unwrap();
        let parent = child.id().unwrap();
        let output = child.stdout.take().unwrap().take(4096);
        let descendant = tokio::time::timeout(Duration::from_secs(10), async {
            let mut lines = BufReader::new(output).lines();
            while let Some(line) = lines.next_line().await.unwrap() {
                if let Some(pid) = line.strip_prefix("JOB_CHILD_PID=") {
                    return pid.parse::<u32>().unwrap();
                }
            }
            panic!("helper did not report a descendant");
        })
        .await
        .unwrap();
        assert!(ProcessIdentity::of(descendant).unwrap().is_some());
        drop(child);
        tokio::time::timeout(Duration::from_secs(5), async {
            while ProcessIdentity::of(parent).unwrap().is_some()
                || ProcessIdentity::of(descendant).unwrap().is_some()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
}
