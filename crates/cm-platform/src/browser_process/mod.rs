mod child;
mod ipc;
mod sandbox;
mod spawn;

pub use child::{BrowserChild, BrowserExit};
pub use ipc::{receive_with_fds, register_browser_socket, send_with_fds};
pub use sandbox::{SandboxObservation, observe_browser_sandbox};
pub use spawn::{BrowserSpawn, spawn_browser_child};
mod attributes;

#[cfg(test)]
mod tests;
