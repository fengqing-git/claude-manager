//! Where a client's connection came in, which alone says whose it is: the daemon's own socket,
//! or the endpoint of a granted session (`plugins::grants`). What a client's hello says of
//! itself never matters for that.

use cm_proto::{Event, Request, plugin_api};

use crate::plugins::grants::{Passage, Session};

pub(crate) enum Origin {
    /// The daemon's own socket: programs of the person at this computer.
    Local,
    /// Someone that person let in through an official plugin.
    Granted(Session),
}

impl Origin {
    pub(crate) fn is_local(&self) -> bool {
        matches!(self, Self::Local)
    }

    /// The daemon welcomed the client.
    pub(crate) fn greeted(&self) {
        if let Self::Granted(session) = self {
            session.greeted();
        }
    }

    /// Whether the client may still be served: the session that let it in may be over.
    pub(crate) fn goes_on(&self) -> bool {
        match self {
            Self::Local => true,
            Self::Granted(session) => session.goes_on(),
        }
    }

    /// Whether the client may go on and make `request`, asked before each of its requests.
    pub(crate) fn passage(&self, request: &Request) -> Passage {
        match self {
            Self::Local => Passage::Open,
            Self::Granted(session) => session.passage(&request.method, &request.params),
        }
    }
}

/// Whether only clients of this computer hear of `event`: the store and the plugins, granted
/// sessions among them, are none of the business of whoever was let in, and the notice window
/// is for whoever sits here.
pub(crate) fn stays_here(event: &Event) -> bool {
    let name = plugin_api::event_name(event);
    ["plugin.", "store.", "deskNotice."]
        .iter()
        .any(|group| name.starts_with(group))
}
