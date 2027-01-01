//! The permission modes in `agy`'s words. It has none in which nobody is asked: in that one this
//! app answers for the person. Some it has for some accounts only.

use cm_chat_proto::PermissionModeId;
use serde_json::Value;

use crate::agy::wire::{list, text};

/// Those a conversation may be in, in the order to show them.
const KNOWN: [PermissionModeId; 5] = [
    PermissionModeId::Default,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Auto,
    PermissionModeId::Plan,
    PermissionModeId::Bypass,
];

const DEFAULT: &str = "default";
const ACCEPT_EDITS: &str = "accept-edits";
const AUTO: &str = "auto";
const PLAN: &str = "plan";

/// Those on offer by an answer that opened a conversation, or while nobody told.
pub(super) fn offered(opened: &Value) -> Vec<PermissionModeId> {
    let rows = opened
        .get("modes")
        .map(|modes| list(modes, "availableModes"));
    let told: Vec<&str> = rows
        .into_iter()
        .flatten()
        .filter_map(|row| text(row, "id"))
        .collect();
    let is_offered = |mode: &PermissionModeId| match mode {
        PermissionModeId::Default | PermissionModeId::Bypass => true,
        PermissionModeId::Auto => told.contains(&AUTO),
        other => told.is_empty() || told.contains(&word_of(*other)),
    };
    KNOWN.into_iter().filter(is_offered).collect()
}

/// `mode` where there is such a one here, else the strictest.
pub(super) fn or_strictest(mode: PermissionModeId) -> PermissionModeId {
    if KNOWN.contains(&mode) {
        mode
    } else {
        PermissionModeId::Default
    }
}

pub(super) fn word_of(mode: PermissionModeId) -> &'static str {
    match mode {
        PermissionModeId::AcceptEdits => ACCEPT_EDITS,
        PermissionModeId::Auto => AUTO,
        PermissionModeId::Plan => PLAN,
        _ => DEFAULT,
    }
}

/// None for one this app has no name for.
pub(super) fn named(word: &str) -> Option<PermissionModeId> {
    match word {
        DEFAULT => Some(PermissionModeId::Default),
        ACCEPT_EDITS => Some(PermissionModeId::AcceptEdits),
        AUTO => Some(PermissionModeId::Auto),
        PLAN => Some(PermissionModeId::Plan),
        _ => None,
    }
}
