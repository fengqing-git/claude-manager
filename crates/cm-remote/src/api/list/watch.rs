//! Following one account's list: `list.watch` opens a stream of [`ListChanges`].

use std::fmt;

use cm_chat_proto::InstanceId;
use serde::{Deserialize, Serialize};

use super::read::{ListChat, ListProject, ListSummary};

/// `list.watch`: follow one account's list, with or without the conversations that only ran in
/// the background, from now on. One stream a session: asking again, as after a gap or for
/// another account, keeps the subscription and follows what this one asks; read `list.get`
/// then. Changes go out at most once a second, merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WatchList {
    pub account: InstanceId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnwatchList {}

/// One event of `list.watch`: what changed together, bringing the list to `revision`. A batch of
/// another account or of the other `background` was sent before the watch changed: leave it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListChanges {
    pub account: InstanceId,
    #[serde(default)]
    pub background: bool,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub changes: Vec<ListChange>,
}

impl fmt::Debug for ListChanges {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ListChanges")
            .field("account", &self.account)
            .field("background", &self.background)
            .field("revision", &self.revision)
            .field("changes", &self.changes)
            .finish()
    }
}

/// Each holds the whole of what changed.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ListChange {
    /// A conversation came or changed: its title, its place, its mark, its tasks.
    Row {
        row: Box<ListChat>,
    },
    /// A conversation went, deleted or left out now.
    RowRemoved {
        session: String,
    },
    Project {
        project: Box<ListProject>,
    },
    ProjectRemoved {
        project: String,
    },
    /// The order of the projects the computer lists, every id of those; one with
    /// `conversations` 0 is in none.
    Order {
        projects: Vec<String>,
    },
    Summary {
        summary: ListSummary,
    },
    /// Too much changed to say, or the phone fell behind: read `list.get` again and keep only
    /// what it gives.
    Reload,
    #[default]
    #[serde(other)]
    Unknown,
}

impl fmt::Debug for ListChange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Row { row } => formatter.debug_tuple("Row").field(&row.chat).finish(),
            Self::RowRemoved { session } => {
                formatter.debug_tuple("RowRemoved").field(session).finish()
            }
            Self::Project { project } => {
                formatter.debug_tuple("Project").field(&project.id).finish()
            }
            Self::ProjectRemoved { project } => formatter
                .debug_tuple("ProjectRemoved")
                .field(project)
                .finish(),
            Self::Order { projects } => formatter
                .debug_tuple("Order")
                .field(&projects.len())
                .finish(),
            Self::Summary { summary } => formatter.debug_tuple("Summary").field(summary).finish(),
            Self::Reload => formatter.write_str("Reload"),
            Self::Unknown => formatter.write_str("Unknown"),
        }
    }
}
