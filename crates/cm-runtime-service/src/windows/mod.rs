//! Privileged broker code. Guest processes run under a fresh S4U logon of the requesting user,
//! or, for a domain or Microsoft Entra ID user, of the hidden local helper account bound to
//! that user.

pub mod client;
mod container;
mod files;
mod firewall;
mod identity;
mod paths;
mod permissions;
mod process;
mod service_control;

pub use files::InstalledRelease;
use identity::Peer;

mod dispatcher;
mod server;
pub use dispatcher::run;
pub use s4u::Removed;
pub use service_control::{install, remove_linux_helpers, start_service, uninstall, verify};

mod event_source;
mod registry;

mod sockets;
mod token;
pub use sockets::tcp_owner;

mod arguments;

mod linux;

mod diagnostics;
mod full_speed;
mod install_path;
mod install_root;
pub use install_root::{
    prepare_install, prepare_repair, uninstall_for_repair, verify_installed_control,
};

mod ownership;
pub use ownership::seal_install;

mod read_member;

mod prune;
pub use crate::payload_prune::Pruned;
pub use prune::{prune_install, remove_release_folders};

mod desktop;
mod s4u;
