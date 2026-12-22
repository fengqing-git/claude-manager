//! The apps' sound server on a socket in the session's folder (`crate::sound`), on a thread of
//! its own: whatever happens to it, the session goes on, at worst without sound.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_desktop_wire::ToHost;

use crate::linux::host::HostLink;
use crate::sound::serve::{Listener, serve};

pub(crate) fn socket_path(dir: &Path) -> PathBuf {
    dir.join("pulse.sock")
}

/// Starts the server; what the apps play goes to this computer while it wants to hear it.
pub(crate) fn start(path: &Path, host: HostLink, heard: Arc<Listener>) -> std::io::Result<()> {
    let socket = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    std::thread::Builder::new()
        .name("sound".into())
        .spawn(move || {
            let ended = serve(
                &socket,
                &heard,
                |client| {
                    rustix::net::sockopt::socket_peercred(client)
                        .is_ok_and(|peer| peer.uid == rustix::process::getuid())
                },
                |block| {
                    let message = ToHost::Sound {
                        position: block.position,
                    };
                    host.send_sound(&message, &block.samples);
                },
            );
            eprintln!("cm-desktop-display: the sound server ended: {ended}");
        })?;
    Ok(())
}
