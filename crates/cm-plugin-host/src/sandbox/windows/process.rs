//! Starting the sandboxed copy: suspended, in an AppContainer at low integrity, with only the
//! handles it is given, in a job that allows it no other process and ends it with the launcher.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::io;
use std::mem::{size_of, size_of_val, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::SECURITY_CAPABILITIES;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_UILIMIT_DESKTOP,
    JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
    JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
    JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::container::Container;

/// `PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY` and `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`:
/// the copy cannot start programs even where the job would let it.
const CHILD_PROCESS_POLICY: usize = 0x0002_000E;
const CHILD_PROCESS_RESTRICTED: u32 = 0x01;

pub(super) struct Launch<'a> {
    pub(super) program: &'a Path,
    pub(super) arguments: Vec<OsString>,
    pub(super) container: &'a Container,
    /// Standard input, output and error; `None` for none.
    pub(super) stdio: [Option<RawHandle>; 3],
    /// Further handles the copy gets, named on its command line.
    pub(super) handles: Vec<RawHandle>,
    /// The job's limit on the copy's committed memory.
    pub(super) memory: Option<usize>,
}

/// Starts the copy and waits for it; its exit code.
pub(super) fn run(launch: &Launch<'_>) -> io::Result<u32> {
    let mut inherited: Vec<HANDLE> = Vec::new();
    for handle in launch.stdio.iter().flatten().chain(&launch.handles) {
        let handle = handle.cast();
        if !inherited.contains(&handle) {
            inherited.push(handle);
        }
    }
    for &handle in &inherited {
        // SAFETY: the handle is open; HANDLE_LIST limits inheritance to these handles.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let security = SECURITY_CAPABILITIES {
        AppContainerSid: launch.container.sid(),
        Capabilities: null_mut(),
        CapabilityCount: 0,
        Reserved: 0,
    };
    let policy = CHILD_PROCESS_RESTRICTED;
    let attributes = Attributes::new(&security, &policy, &inherited)?;
    let mut line = command_line(launch.program, &launch.arguments);
    let program = wide_path(launch.program);
    let directory = launch.program.parent().map(wide_path);
    let environment = environment();
    // SAFETY: zeroed STARTUPINFOEXW is a valid empty value, filled in below.
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    let [input, output, error] = launch
        .stdio
        .map(|handle| handle.map_or(null_mut(), |h| h.cast()));
    startup.StartupInfo.hStdInput = input;
    startup.StartupInfo.hStdOutput = output;
    startup.StartupInfo.hStdError = error;
    startup.lpAttributeList = attributes.pointer();
    let mut information = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is live for the call; the attribute list scopes inheritance to the
    // handles above and sets the AppContainer.
    let created = unsafe {
        CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            // No console at all: for `CREATE_NO_WINDOW` Windows 10 starts a `conhost.exe`, which
            // the sandbox refuses, and the process dies at once (0xC0000142).
            CREATE_SUSPENDED
                | EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT
                | DETACHED_PROCESS,
            environment.as_ptr().cast(),
            directory
                .as_ref()
                .map_or(null(), |directory| directory.as_ptr()),
            &raw const startup.StartupInfo,
            &raw mut information,
        )
    };
    if created == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful creation hands over both handles.
    let process = unsafe { OwnedHandle::from_raw_handle(information.hProcess) };
    // SAFETY: as above.
    let thread = unsafe { OwnedHandle::from_raw_handle(information.hThread) };
    let started = job(launch.memory).and_then(|job| {
        // SAFETY: both handles are owned; the copy has not run an instruction yet.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the thread handle is owned and the thread suspended.
        if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    });
    let job = match started {
        Ok(job) => job,
        Err(error) => {
            // SAFETY: the process handle is owned; the copy never ran.
            unsafe { TerminateProcess(process.as_raw_handle(), 1) };
            return Err(error);
        }
    };
    drop(thread);
    // SAFETY: the process handle is owned.
    if unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
        return Err(io::Error::last_os_error());
    }
    let mut code = 0;
    // SAFETY: the process handle is owned and `code` valid for the write.
    if unsafe { GetExitCodeProcess(process.as_raw_handle(), &raw mut code) } == 0 {
        return Err(io::Error::last_os_error());
    }
    drop(job);
    Ok(code)
}

/// A job with a single process in it, ended when the launcher's handle closes.
fn job(memory: Option<usize>) -> io::Result<OwnedHandle> {
    // SAFETY: an unnamed job with a handle that is not inherited.
    let handle = unsafe { CreateJobObjectW(null(), null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful creation hands over the handle.
    let job = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    if let Some(memory) = memory {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limits.ProcessMemoryLimit = memory;
    }
    // SAFETY: the structure is live and sized as passed.
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
        UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
            | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
            | JOB_OBJECT_UILIMIT_EXITWINDOWS
            | JOB_OBJECT_UILIMIT_GLOBALATOMS
            | JOB_OBJECT_UILIMIT_HANDLES
            | JOB_OBJECT_UILIMIT_READCLIPBOARD
            | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
            | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    };
    // SAFETY: as above.
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectBasicUIRestrictions,
            (&raw const ui).cast(),
            size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new(security: &SECURITY_CAPABILITIES, policy: &u32, handles: &[HANDLE]) -> io::Result<Self> {
        let count = 3;
        let mut size = 0;
        // SAFETY: the documented size query with no list.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &raw mut size) };
        if size == 0 || size > 65_536 {
            return Err(io::Error::other("no room for the process attributes"));
        }
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: the storage is aligned and has the size asked for.
        if unsafe {
            InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), count, 0, &raw mut size)
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let list = Self(storage);
        list.update(
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            std::ptr::from_ref(security).cast(),
            size_of::<SECURITY_CAPABILITIES>(),
        )?;
        list.update(
            CHILD_PROCESS_POLICY,
            std::ptr::from_ref(policy).cast(),
            size_of::<u32>(),
        )?;
        list.update(
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handles.as_ptr().cast(),
            size_of_val(handles),
        )?;
        Ok(list)
    }

    fn update(
        &self,
        attribute: usize,
        value: *const std::ffi::c_void,
        size: usize,
    ) -> io::Result<()> {
        // SAFETY: the value outlives the list, which outlives process creation.
        if unsafe {
            UpdateProcThreadAttribute(
                self.pointer(),
                0,
                attribute,
                value,
                size,
                null_mut(),
                null(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn pointer(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_ptr().cast_mut().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the list was initialized in `new`.
        unsafe { DeleteProcThreadAttributeList(self.pointer()) };
    }
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Only what Windows itself looks for, the rest of the daemon's environment stays out:
/// `SystemRoot`, and `LOCALAPPDATA`, without which Windows 10 refuses to start a process in an
/// AppContainer (error 203); Windows points it at the container's own folder.
fn environment() -> Vec<u16> {
    let variables = ["LOCALAPPDATA", "SystemRoot"]
        .map(|name| (name, std::env::var_os(name)))
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)));
    environment_block(variables)
}

/// `NAME=value` strings in the order given, which Windows wants sorted by name, each ending in a
/// null; two more nulls end the block, as an empty one needs.
fn environment_block<'a>(variables: impl IntoIterator<Item = (&'a str, OsString)>) -> Vec<u16> {
    let mut block: Vec<u16> = Vec::new();
    for (name, value) in variables {
        block.extend(name.encode_utf16());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.extend([0, 0]);
    block
}

/// The command line as the C runtime of the copy splits it again.
fn command_line(program: &Path, arguments: &[OsString]) -> Vec<u16> {
    let mut line = Vec::new();
    quote(&mut line, program.as_os_str());
    for argument in arguments {
        line.push(u16::from(b' '));
        quote(&mut line, argument);
    }
    line.push(0);
    line
}

fn quote(line: &mut Vec<u16>, argument: &std::ffi::OsStr) {
    let wide: Vec<u16> = argument.encode_wide().collect();
    let plain = !wide.is_empty()
        && !wide
            .iter()
            .any(|&unit| matches!(unit, 0x20 | 0x09 | 0x0A | 0x0B | 0x22));
    if plain {
        line.extend(wide);
        return;
    }
    line.push(u16::from(b'"'));
    let mut backslashes = 0;
    for unit in wide {
        if unit == u16::from(b'\\') {
            backslashes += 1;
            continue;
        }
        let repeat = if unit == u16::from(b'"') {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        line.extend(std::iter::repeat_n(u16::from(b'\\'), repeat));
        backslashes = 0;
        line.push(unit);
    }
    line.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes * 2));
    line.push(u16::from(b'"'));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quoted(argument: &str) -> String {
        let mut line = Vec::new();
        quote(&mut line, std::ffi::OsStr::new(argument));
        String::from_utf16(&line).unwrap()
    }

    #[test]
    fn the_environment_holds_what_windows_needs_in_order() {
        let block = environment_block([
            ("LOCALAPPDATA", OsString::from(r"C:\Users\a\AppData\Local")),
            ("SystemRoot", OsString::from(r"C:\Windows")),
        ]);
        let expected: Vec<u16> =
            "LOCALAPPDATA=C:\\Users\\a\\AppData\\Local\0SystemRoot=C:\\Windows\0\0\0"
                .encode_utf16()
                .collect();
        assert_eq!(block, expected);
        assert_eq!(environment_block([]), [0, 0]);
    }

    #[test]
    fn arguments_are_quoted_as_the_c_runtime_reads_them() {
        assert_eq!(quoted("plain"), "plain");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted(r"C:\Program Files\x"), r#""C:\Program Files\x""#);
        assert_eq!(quoted(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quoted(r"a b\"), r#""a b\\""#);
    }
}
