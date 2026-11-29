//! One per VM: starts QEMU in a sandbox, serves its shared folders, and takes the VM down as
//! soon as the daemon goes away. See `docs/vm.md`.

#[cfg(target_os = "macos")]
mod console;
#[cfg(target_os = "macos")]
mod control;
#[cfg(target_os = "macos")]
mod lock;
#[cfg(target_os = "macos")]
mod qemu;
#[cfg(target_os = "macos")]
mod sandbox;
#[cfg(target_os = "macos")]
mod supervisor;

use std::process::ExitCode;

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    supervisor::main()
}

#[cfg(not(target_os = "macos"))]
fn main() -> ExitCode {
    eprintln!("cm-vmhelper only runs on macOS");
    ExitCode::FAILURE
}
