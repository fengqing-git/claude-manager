//! Mounting the conversation view over `~/.claude/projects` without hiding what Linux's own disk
//! has there (`docs/conversation-sync.md`): the disk's conversations go into the view, those in
//! use before it is mounted and the rest beside it.

use super::{BindMount, DesiredMounts};
use crate::quote::quote;

/// The conversation view's share key: the account's own projects plus the library's.
pub const CONVERSATIONS_KEY: &str = "conversations";

/// Below the user's home: how the last move of the disk's conversations into the view went, as
/// the helper's JSON summary. Missing while they are being moved.
pub const CONVERSATIONS_MIGRATION_REPORT: &str = ".claude/.cm-conversations-migration.json";

/// Locked (`flock`) from before the view is mounted until the move into it has ended.
pub const CONVERSATIONS_MOVE_LOCK: &str = "/run/cm-conversations/moving";

/// Below the user's home: what the last move got through, so that a conversation deleted from
/// the view since does not come back from the disk.
const MARKER: &str = ".claude/.cm-conversations-migrated";

const MOUNT: &str = include_str!("conversations.sh");

pub(super) fn is_view(desired: &DesiredMounts, bind: &BindMount) -> bool {
    bind.key == CONVERSATIONS_KEY && desired.sessions_key.as_ref() == Some(&bind.key)
}

pub(super) fn mount_step(desired: &DesiredMounts, bind: &BindMount) -> String {
    let owner = &desired.owner;
    let below_home = |path: &str| quote(&format!("{}/{path}", owner.home));
    format!(
        "{MOUNT}cm_view {key} {target} {user} {claude} {marker} {report} {helper}",
        key = quote(&bind.key),
        target = quote(&bind.target),
        user = quote(&owner.user),
        claude = below_home(".claude"),
        marker = below_home(MARKER),
        report = below_home(CONVERSATIONS_MIGRATION_REPORT),
        helper = crate::assets::CONVERSATIONS_MIGRATE,
    )
}
