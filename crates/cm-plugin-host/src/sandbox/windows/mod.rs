//! Windows: the host the daemon starts is only a launcher. It opens the files, starts itself
//! again inside an AppContainer (low integrity, no capabilities) and a job object, hands over
//! standard input and output and the files as handles, and waits for the copy, whose exit code
//! it passes on. If the launcher is ended, the job ends the copy.
#![allow(unsafe_code)]

mod container;
mod process;

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenIsAppContainer};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::{Exit, precompile, run};
use container::Container;
use process::Launch;

/// Room for the host itself, its code and its buffers beside the plugin's memory.
const HOST_ROOM: u64 = 512 << 20;

/// Refuses to go on outside an AppContainer: `--sandboxed` is for the launcher's copy only.
pub(crate) fn inside() -> io::Result<()> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of this process, and `token` valid for the write.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful open hands over the token handle.
    let token = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(token) };
    let mut contained: u32 = 0;
    let mut length = 0;
    // SAFETY: `contained` is a DWORD as this information class asks.
    let queried = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenIsAppContainer,
            (&raw mut contained).cast(),
            size_of::<u32>() as u32,
            &raw mut length,
        )
    };
    if queried == 0 {
        return Err(io::Error::last_os_error());
    }
    if contained == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the sandboxed copy is not in an AppContainer",
        ));
    }
    Ok(())
}

/// Deletes the AppContainer profile of the plugin `slug`, which `launch_run` made.
pub(crate) fn delete(slug: &str) -> io::Result<()> {
    container::delete(&container::plugin_name(slug))
}

/// A file handed over by the launcher, read whole.
pub(crate) fn read_inherited(handle: usize, limit: u64) -> io::Result<Vec<u8>> {
    // SAFETY: the launcher passed this handle to this process for it to own.
    let file = unsafe { File::from_raw_handle(handle as RawHandle) };
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the file is too large",
        ));
    }
    Ok(bytes)
}

/// The file the launcher handed over for the output.
pub(crate) fn write_inherited(handle: usize, bytes: &[u8]) -> io::Result<()> {
    // SAFETY: as in `read_inherited`.
    let mut file = unsafe { File::from_raw_handle(handle as RawHandle) };
    file.write_all(bytes)?;
    file.sync_all()
}

fn exit_of(code: u32) -> Exit {
    match code {
        0 => Exit::Done,
        1 => Exit::Failed,
        3 => Exit::Stale,
        _ => Exit::Crashed,
    }
}

fn stdio() -> [Option<RawHandle>; 3] {
    let handle = |raw: RawHandle| (!raw.is_null()).then_some(raw);
    [
        handle(io::stdin().as_raw_handle()),
        handle(io::stdout().as_raw_handle()),
        handle(io::stderr().as_raw_handle()),
    ]
}

pub(crate) fn launch_run(options: &run::Options) -> Exit {
    let launched = (|| -> io::Result<u32> {
        let component = File::open(&options.component)?;
        let program = std::env::current_exe()?;
        let container = Container::open(
            &container::plugin_name(&options.plugin),
            &format!("Claude Manager plugin {}", options.plugin),
        )?;
        let mut arguments: Vec<OsString> = vec![
            "run".into(),
            "--plugin".into(),
            options.plugin.clone().into(),
            "--version".into(),
            options.version.clone().into(),
            "--component".into(),
            options.component.clone().into(),
            "--busy-limit-ms".into(),
            options.busy_limit.as_millis().to_string().into(),
            "--sandboxed".into(),
            (component.as_raw_handle() as usize).to_string().into(),
        ];
        if let Some(memory) = options.memory {
            arguments.extend(["--memory-mib".into(), (memory >> 20).to_string().into()]);
        }
        process::run(&Launch {
            program: &program,
            arguments,
            container: &container,
            stdio: stdio(),
            handles: vec![component.as_raw_handle()],
            memory: options
                .memory
                .map(|memory| usize::try_from(memory + HOST_ROOM).unwrap_or(usize::MAX)),
        })
    })();
    match launched {
        Ok(code) => exit_of(code),
        Err(error) => {
            eprintln!("cm-plugin-host: the sandbox could not be started: {error}");
            Exit::Failed
        }
    }
}

pub(crate) fn launch_precompile(options: &precompile::Options) -> Exit {
    let launched = (|| -> io::Result<u32> {
        if let Some(summary) = precompile::unchanged(options).map_err(io::Error::other)? {
            println!("{}", serde_json::to_string(&summary).unwrap_or_default());
            return Ok(0);
        }
        let component = File::open(&options.component)?;
        let partial = precompile::partial_path(&options.out)?;
        let output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial)?;
        let program = std::env::current_exe()?;
        let container = Container::open(container::COMPILER, "Claude Manager plugin compiler")?;
        let handle =
            |file: &File| -> OsString { (file.as_raw_handle() as usize).to_string().into() };
        let arguments: Vec<OsString> = vec![
            "precompile".into(),
            options.component.clone().into(),
            options.out.clone().into(),
            "--sandboxed".into(),
            handle(&component),
            handle(&output),
        ];
        let [_, out, error] = stdio();
        let code = process::run(&Launch {
            program: &program,
            arguments,
            container: &container,
            stdio: [None, out, error],
            handles: vec![component.as_raw_handle(), output.as_raw_handle()],
            memory: None,
        });
        drop(output);
        let finished = code.and_then(|code| {
            if code == 0 {
                std::fs::rename(&partial, &options.out)?;
            }
            Ok(code)
        });
        if !matches!(finished, Ok(0)) {
            let _ = std::fs::remove_file(&partial);
        }
        finished
    })();
    match launched {
        Ok(code) => exit_of(code),
        Err(error) => {
            eprintln!("cm-plugin-host: the sandbox could not be started: {error}");
            Exit::Failed
        }
    }
}
