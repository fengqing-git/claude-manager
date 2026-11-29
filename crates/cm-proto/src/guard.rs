//! The git guard: what it reverted or quarantined in shared repositories (`guard.*`).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Something an account's Linux wrote into a git repository in a shared folder, which the
/// Mac could have run, and which the guard took back out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GuardItem {
    pub id: String,
    pub time: Timestamp,
    pub kind: GuardItemKind,
    /// The shared folder.
    pub folder: String,
    /// The repository: its working tree, or its git folder when it has none.
    pub repo: String,
    /// The configuration file, hooks folder, or link that was changed.
    pub path: String,
    /// The configuration keys taken out, the hooks moved away, or where the link pointed.
    pub details: Vec<String>,
    /// Commands of the accounts that could change the folder then, such as `claude2`.
    pub accounts: Vec<String>,
    pub state: GuardItemState,
    /// Whether `guard.restore` can put it back now.
    pub restorable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum GuardItemKind {
    /// Configuration entries that make git run programs were taken out of a file.
    Config,
    /// Hook files were moved out of a hooks folder.
    Hook,
    /// A `.git` file or link that pointed somewhere else was moved away.
    Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum GuardItemState {
    /// The saved copy is kept and can be put back.
    Quarantined,
    /// The user put it back.
    Restored,
    /// The saved copy was dropped to make room for newer ones.
    Expired,
}

/// Parameters of `guard.restore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GuardTarget {
    pub id: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn items_use_camel_case_on_the_wire() {
        let item = GuardItem {
            id: "7".to_owned(),
            time: Timestamp::UNIX_EPOCH,
            kind: GuardItemKind::Config,
            folder: "/Users/me/Developer".to_owned(),
            repo: "/Users/me/Developer/app".to_owned(),
            path: "/Users/me/Developer/app/.git/config".to_owned(),
            details: vec!["core.fsmonitor".to_owned()],
            accounts: vec!["claude2".to_owned()],
            state: GuardItemState::Quarantined,
            restorable: true,
        };
        assert_eq!(
            serde_json::to_value(&item).unwrap(),
            json!({
                "id": "7",
                "time": "1970-01-01T00:00:00Z",
                "kind": "config",
                "folder": "/Users/me/Developer",
                "repo": "/Users/me/Developer/app",
                "path": "/Users/me/Developer/app/.git/config",
                "details": ["core.fsmonitor"],
                "accounts": ["claude2"],
                "state": "quarantined",
                "restorable": true
            })
        );
    }
}
