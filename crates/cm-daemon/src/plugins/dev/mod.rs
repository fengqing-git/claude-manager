//! Developer mode (`docs/plugins.md`, «在自己電腦上開發»): on this computer only, a developer at
//! the store loads a plugin from a folder; the `cm-plugin` installed with the app checks,
//! builds and packs it, and it is installed and run the way store plugins are, marked as loaded
//! from a folder. Turning it on takes the system's verification of the person; it goes off by
//! itself when they sign out, someone else signs in or the store no longer counts them as a
//! developer.

mod builder;
mod document;
pub(crate) mod handlers;
mod identity;
mod mode;
mod report;
pub(crate) mod sdk;
mod service;
mod toolchain;
pub(crate) mod tools;
mod verify;
mod watch;

use std::sync::Arc;

use cm_platform::system_locale;
use jiff::Timestamp;

pub(crate) use self::service::{DevMode, Setup, Timing};
use crate::daemon::Daemon;

/// Starts developer mode once the installer is there, and follows who is signed in and the app's
/// language until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let Some(installer) = daemon.plugin_installs.get().cloned() else {
        return;
    };
    let preferences = daemon.preferences.subscribe();
    let languages = daemon.preferences.subscribe();
    let dev = DevMode::new(Setup {
        data_dir: daemon.paths.data_dir().to_owned(),
        installer,
        developers: Arc::new(identity::StoreDevelopers::new(Arc::clone(&daemon.auth))),
        verifier: verifier(daemon),
        packer: Arc::new(builder::CmPlugin::new(daemon.mcp.login_environment())),
        events: daemon.events.clone(),
        language: Box::new(move || {
            let preference = preferences.borrow().language;
            preference.resolve(system_locale().as_deref())
        }),
        timing: Timing::APP,
        clock: Box::new(Timestamp::now),
    });
    if daemon.developer_mode.set(Arc::clone(&dev)).is_err() {
        return;
    }
    daemon
        .mcp
        .bind_developer(Arc::new(crate::mcp::builtin_developer::DaemonBacking::new(
            Arc::downgrade(daemon),
        )));
    tokio::spawn(Arc::clone(&dev).follow_language(languages));
    tokio::spawn(dev.follow());
}

fn verifier(daemon: &Daemon) -> Arc<dyn verify::Verifier> {
    #[cfg(feature = "fake")]
    {
        if verify::given(daemon.paths.profile()) {
            return Arc::new(verify::GivenVerifier);
        }
    }
    Arc::new(verify::SystemVerifier(daemon.remote.clone()))
}
