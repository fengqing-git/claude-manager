//! Authenticated local broker protocol and release verification for Windows guests.

pub mod manifest;
pub mod protocol;

#[cfg(windows)]
pub mod windows;

pub mod linux;

pub mod container;

#[cfg(any(windows, test))]
mod frame;

#[cfg(all(test, not(windows)))]
#[path = "windows/install_path.rs"]
mod install_path_tests;

#[cfg(any(windows, test))]
mod drive_path;

#[cfg(any(windows, test))]
mod install_acl_policy;

#[cfg(any(windows, test))]
pub mod install_refusal;

#[cfg(any(windows, test))]
mod service_policy;

#[cfg(any(windows, test))]
mod startup_diagnostics;

#[cfg(any(windows, test))]
mod firewall_names;

#[cfg(any(windows, test))]
mod process_context;

#[cfg(any(windows, test))]
mod linux_environment;

#[cfg(any(windows, test))]
mod launch_path;

#[cfg(any(windows, test))]
mod linux_arguments;

#[cfg(any(windows, test))]
pub mod linux_cpu_policy;

#[cfg(any(windows, test))]
pub mod linux_memory_policy;

#[cfg(any(windows, test))]
mod exit_drain;

#[cfg(any(windows, test))]
mod s4u_policy;

#[cfg(any(windows, test))]
mod helper_account_policy;

#[cfg(any(windows, test))]
mod helper_test;

#[cfg(any(windows, test))]
mod linux_network_policy;

#[cfg(any(windows, test))]
mod linux_acl_policy;

#[cfg(any(windows, test))]
mod linux_location_policy;

#[cfg(any(windows, test))]
mod verified_member;

#[cfg(any(windows, test))]
mod payload_prune;
