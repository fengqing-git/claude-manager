//! Installing, updating and removing the store's plugins (`docs/plugins.md`): every package is
//! checked against its signed document before it is unpacked, every release appears whole or
//! not at all, a new release that does not start gives way to the one before, and what the
//! store's blocklist names stops or goes. The list of what is installed is `installed.json`
//! (`state.rs`); the folders are described in `layout.rs`.

mod adding;
mod checks;
#[cfg(test)]
pub(crate) mod fakes;
mod files;
mod folder;
pub(crate) mod handlers;
mod layout;
mod loaded;
mod manifest;
mod members;
mod names;
pub(crate) mod ports;
mod prepare;
mod progress;
mod recovery;
mod release;
mod removing;
mod runner;
mod service;
mod state;
mod switches;
#[cfg(test)]
pub(crate) mod testing;
pub(super) mod unpack;
mod updating;
mod view;
mod waiting;

use std::sync::{Arc, Weak};

use cm_platform::system_locale;
use cm_proto::Event;
use jiff::Timestamp;
use tokio::sync::broadcast::error::RecvError;

pub(crate) use self::folder::{
    FolderOrigin, FolderPackage, FolderPlugin, developer_mode_off, folder_plugin_id,
};
pub(crate) use self::layout::{remove_tree, write_atomically};
pub(crate) use self::manifest::{Manifest, pick};
pub(crate) use self::members::{Member, Turn};
pub(crate) use self::names::folder_slug;
pub(crate) use self::service::{Installer, Setup, Timing};
use crate::daemon::Daemon;

/// Starts the installer once the daemon is up: repairs what an earlier run left, starts the
/// plugins that are on if someone is signed in, then follows the blocklist, updates, what
/// updates wait for, removed plugins' data, who is signed in, the app's language and deleted
/// accounts until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let preferences = daemon.preferences.subscribe();
    let languages = daemon.preferences.subscribe();
    let sign_ins = daemon.auth.watch_changes();
    let signed_in = signed_in(daemon);
    let stopping = daemon.shutdown.clone();
    let installer = Installer::new(Setup {
        data_dir: daemon.paths.data_dir().to_owned(),
        store: Arc::clone(&daemon.app_store) as Arc<dyn ports::Store>,
        runner: Arc::new(runner::Processes(Arc::clone(&daemon.plugins))),
        compiler: Arc::new(ports::HostCompiler::default()),
        sandboxes: Arc::new(ports::HostSandboxes::default()),
        events: daemon.events.clone(),
        language: Box::new(move || {
            let preference = preferences.borrow().language;
            preference.resolve(system_locale().as_deref())
        }),
        signed_in: signed_in.is_some(),
        here: checks::Here::current(),
        timing: Timing::APP,
        clock: Box::new(Timestamp::now),
    });
    if daemon.plugin_installs.set(Arc::clone(&installer)).is_err() {
        return;
    }
    let events = daemon.events.subscribe();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        if let Err(error) = installer.recover().await {
            tracing::error!(%error, "the installed plugins could not be read; none of them run");
            return;
        }
        if let Some(daemon) = daemon.upgrade() {
            installer
                .forget_missing_accounts(|account| daemon.instances.get(account).is_some())
                .await;
        }
        tokio::spawn(Arc::clone(&installer).follow_blocklist());
        tokio::spawn(Arc::clone(&installer).follow_updates());
        tokio::spawn(Arc::clone(&installer).follow_waiting(stopping));
        tokio::spawn(Arc::clone(&installer).follow_purges());
        tokio::spawn(Arc::clone(&installer).follow_language(languages));
        if let (Some(changes), Some(auth)) = (
            sign_ins,
            daemon.upgrade().map(|daemon| Arc::clone(&daemon.auth)),
        ) {
            let member = members::Member::new(&signed_in);
            let who = move || auth.signed_in_user();
            tokio::spawn(Arc::clone(&installer).follow_members(changes, member, who));
        }
        follow_accounts(installer, daemon, events).await;
    });
}

/// Who plugins run for: whoever is signed in; a daemon without a server asks for no one.
fn signed_in(daemon: &Daemon) -> members::SignedIn {
    if daemon.auth.server().is_none() {
        return Some(None);
    }
    daemon.auth.signed_in_user()
}

/// Lets go of each account that is deleted.
async fn follow_accounts(
    installer: Arc<Installer>,
    daemon: Weak<Daemon>,
    mut events: tokio::sync::broadcast::Receiver<Event>,
) {
    loop {
        match events.recv().await {
            Ok(Event::InstanceRemoved(removed)) => installer.account_removed(removed.id).await,
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => {
                let Some(daemon) = daemon.upgrade() else {
                    return;
                };
                installer
                    .forget_missing_accounts(|account| daemon.instances.get(account).is_some())
                    .await;
            }
            Err(RecvError::Closed) => return,
        }
    }
}
