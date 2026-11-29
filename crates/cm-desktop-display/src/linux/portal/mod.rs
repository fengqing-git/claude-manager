//! Claude Desktop's file chooser portal backend on the session bus. xdg-desktop-portal sends
//! `org.freedesktop.impl.portal.FileChooser` here (`claudemanager-portals.conf`): folder
//! choosers go to this computer's picker through the Wayland loop, everything else to
//! xdg-desktop-portal-gtk unchanged.
//!
//! Calls run as tasks on zbus's own executor thread and never block it: what needs the link
//! to this computer goes to the Wayland loop as an [`Event`], and the answer comes back on a
//! oneshot channel.

mod forward;
mod request;
mod service;

use std::collections::HashMap;
use std::time::Instant;

use cm_desktop_wire::ListingError;
use futures::channel::oneshot;
use zbus::zvariant::OwnedValue;

use crate::chooser::floor::Outcome;
use crate::chooser::listing::Listing;
use crate::chooser::options::FolderRequest;

const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.claudemanager";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const GTK_NAME: &str = "org.freedesktop.impl.portal.desktop.gtk";
const FILE_CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
/// Events queued for the Wayland loop at most. Calls in flight are capped, each queues at
/// most three (open, close, hold), and the worker threads are capped too, so this never
/// fills; a full queue answers the call as failed rather than blocking zbus.
pub(crate) const MAX_EVENTS: usize = 64;

pub(crate) type Results = HashMap<String, OwnedValue>;
pub(crate) type Events = calloop::channel::SyncSender<Event>;
pub(crate) type Reply = oneshot::Sender<Outcome>;

/// For the Wayland loop, from zbus's thread and the chooser's worker threads.
pub(crate) enum Event {
    /// A folder chooser call, answered through `reply`.
    Open {
        handle: String,
        request: FolderRequest,
        reply: Reply,
    },
    /// The app withdrew the call at `handle`.
    Close { handle: String },
    /// Wakes `wake` at `at`: a cancel waiting for the floor.
    Hold {
        at: Instant,
        wake: oneshot::Sender<()>,
    },
    /// A listing for the chooser `request` finished.
    Listed {
        request: u32,
        listing: u32,
        path: String,
        result: Result<Listing, ListingError>,
    },
    /// The chosen folders of `request` that exist in Linux.
    Checked { request: u32, folders: Vec<String> },
}

/// Owns the portal's name on the session bus; `serves_folders` is false when there is no home
/// to start browsing at, and folder choosers go to GTK too. Without a bus or the name, says so
/// once: the app still runs, with no file chooser.
pub(crate) fn start(events: Events, serves_folders: bool) -> Option<zbus::blocking::Connection> {
    let chooser = service::FileChooser::new(events, serves_folders);
    let built = zbus::blocking::connection::Builder::session()
        .and_then(|builder| builder.name(BUS_NAME))
        .and_then(|builder| builder.serve_at(PORTAL_PATH, chooser))
        .and_then(zbus::blocking::connection::Builder::build);
    match built {
        Ok(connection) => Some(connection),
        Err(error) => {
            eprintln!(
                "cm-desktop-display: not serving the file chooser portal: {}",
                reason(&error)
            );
            None
        }
    }
}

/// What went wrong, without the addresses or messages a D-Bus error may carry.
fn reason(error: &zbus::Error) -> String {
    match error {
        zbus::Error::NameTaken => "the name is taken".to_owned(),
        zbus::Error::Address(_) => "no session bus address".to_owned(),
        zbus::Error::InputOutput(error) => format!("I/O error ({:?})", error.kind()),
        zbus::Error::MethodError(name, _, _) => format!("D-Bus error {}", name.as_str()),
        zbus::Error::FDO(error) => format!("D-Bus error {}", zbus::DBusError::name(&**error)),
        _ => "a D-Bus failure".to_owned(),
    }
}
