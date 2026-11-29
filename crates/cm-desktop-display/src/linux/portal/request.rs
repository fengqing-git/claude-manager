//! `org.freedesktop.impl.portal.Request` at a call's handle, for as long as the call is open:
//! xdg-desktop-portal closes it when the app withdraws the request or goes away.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, interface};

use super::{Event, Events, forward};

pub(super) enum Request {
    /// A folder chooser this computer shows: the Wayland loop withdraws it.
    Folders { events: Events, handle: String },
    /// A call GTK's portal has: its own request object at the same path closes it.
    Forwarded {
        handle: OwnedObjectPath,
        closed: Arc<AtomicBool>,
    },
}

impl Request {
    pub(super) fn folders(events: Events, handle: String) -> Self {
        Self::Folders { events, handle }
    }

    pub(super) fn forwarded(handle: OwnedObjectPath, closed: Arc<AtomicBool>) -> Self {
        Self::Forwarded { handle, closed }
    }
}

#[interface(
    name = "org.freedesktop.impl.portal.Request",
    introspection_docs = false
)]
impl Request {
    async fn close(&self, #[zbus(connection)] connection: &Connection) -> zbus::fdo::Result<()> {
        match self {
            Self::Folders { events, handle } => events
                .try_send(Event::Close {
                    handle: handle.clone(),
                })
                .map_err(|_| zbus::fdo::Error::Failed("the session is ending".to_owned())),
            Self::Forwarded { handle, closed } => {
                closed.store(true, Ordering::Release);
                forward::close(connection, handle).await.map_err(|error| {
                    zbus::fdo::Error::Failed(format!(
                        "closing GTK's file chooser failed: {}",
                        super::reason(&error)
                    ))
                })
            }
        }
    }
}
