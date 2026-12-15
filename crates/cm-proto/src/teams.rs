//! Who a member of a project (`docs/crew.md`) is, how it looks, and who did something.

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

/// Most folders one project has.
pub const MAX_TEAM_FOLDERS: usize = 16;
/// Most characters of a text avatar (a monogram such as `監` or `UI`).
pub const MAX_ROLE_MONOGRAM_CHARS: usize = 2;

/// Whether `id` is a project's id, a team's of before the crew too: `g` and five lowercase
/// letters or digits.
pub fn is_team_id(id: &str) -> bool {
    is_short_id(id, b'g')
}

/// Whether `id` is a goal id: `o` and five lowercase letters or digits.
pub fn is_goal_id(id: &str) -> bool {
    is_short_id(id, b'o')
}

/// Whether `id` is a role id of a team of before the crew: a preset's (`coding`) or a role the
/// person added (`r` and five lowercase letters or digits). Safe in file names.
pub fn is_role_id(id: &str) -> bool {
    TeamRolePreset::ALL.iter().any(|preset| preset.id() == id) || is_short_id(id, b'r')
}

fn is_short_id(id: &str, prefix: u8) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 6
        && bytes[0] == prefix
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// The roles every team of before the crew started with. A preset role's id is
/// [`TeamRolePreset::id`], the same in every team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamRolePreset {
    /// 駕駛員: runs the main conversations, splits the work and hands it to roles.
    Lead,
    /// 調研
    Research,
    /// 產品規劃
    Product,
    /// 架構設計
    Architecture,
    /// UI 設計
    UiDesign,
    /// 程式設計
    Coding,
    /// 程式碼審查
    CodeReview,
    /// 測試
    Testing,
    /// 調試
    Debugging,
    /// 驗收
    Acceptance,
    /// 運維: deploys and releases, fully automatic.
    Operations,
    /// 文件撰寫
    Docs,
}

impl TeamRolePreset {
    pub const ALL: [Self; 12] = [
        Self::Lead,
        Self::Research,
        Self::Product,
        Self::Architecture,
        Self::UiDesign,
        Self::Coding,
        Self::CodeReview,
        Self::Testing,
        Self::Debugging,
        Self::Acceptance,
        Self::Operations,
        Self::Docs,
    ];

    /// The role's id in every team; the wire name of the preset.
    pub fn id(self) -> &'static str {
        match self {
            Self::Lead => "lead",
            Self::Research => "research",
            Self::Product => "product",
            Self::Architecture => "architecture",
            Self::UiDesign => "ui_design",
            Self::Coding => "coding",
            Self::CodeReview => "code_review",
            Self::Testing => "testing",
            Self::Debugging => "debugging",
            Self::Acceptance => "acceptance",
            Self::Operations => "operations",
            Self::Docs => "docs",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.id() == id)
    }

    /// The avatar a preset role starts with, in every team.
    pub fn default_avatar(self) -> TeamRoleAvatar {
        let (icon, color) = match self {
            Self::Lead => (TeamRoleIcon::Lead, TeamColor::Amber),
            Self::Research => (TeamRoleIcon::Research, TeamColor::Teal),
            Self::Product => (TeamRoleIcon::Product, TeamColor::Violet),
            Self::Architecture => (TeamRoleIcon::Architecture, TeamColor::Indigo),
            Self::UiDesign => (TeamRoleIcon::Design, TeamColor::Pink),
            Self::Coding => (TeamRoleIcon::Code, TeamColor::Blue),
            Self::CodeReview => (TeamRoleIcon::Review, TeamColor::Orange),
            Self::Testing => (TeamRoleIcon::Test, TeamColor::Green),
            Self::Debugging => (TeamRoleIcon::Debug, TeamColor::Red),
            Self::Acceptance => (TeamRoleIcon::Acceptance, TeamColor::Teal),
            Self::Operations => (TeamRoleIcon::Operations, TeamColor::Slate),
            Self::Docs => (TeamRoleIcon::Docs, TeamColor::Violet),
        };
        TeamRoleAvatar::Icon { icon, color }
    }
}

/// One of the built-in role pictures; the app draws them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamRoleIcon {
    Lead,
    Research,
    Product,
    Architecture,
    Design,
    Code,
    Review,
    Test,
    Debug,
    Acceptance,
    Operations,
    Docs,
    Security,
    Performance,
    Data,
    Translate,
    Writing,
    Marketing,
}

/// The app's palette for role avatars; each has a light and a dark shade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamColor {
    Slate,
    Red,
    Orange,
    Amber,
    Green,
    Teal,
    Blue,
    Indigo,
    Violet,
    Pink,
}

/// How a member looks: a built-in icon on a color, a monogram, or a picture the person gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum TeamRoleAvatar {
    Icon {
        icon: TeamRoleIcon,
        color: TeamColor,
    },
    /// At most [`MAX_ROLE_MONOGRAM_CHARS`] characters, no control characters.
    Text { text: String, color: TeamColor },
    /// Set only by `crew.setMemberImage`; `crew.memberImage` fetches the picture once per
    /// version. Anything else takes it only unchanged.
    Image { version: String },
}

/// One worker: an account (Claude Code in its Linux) or an agent
/// on this computer (`HostAgent::id`). On the wire `{"account": "<uuid>"}` or
/// `{"agent": "a7k2"}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamMemberRef {
    Account(InstanceId),
    Agent(String),
}

impl TeamMemberRef {
    /// How the store names it: `account:<uuid>` or `agent:<id>` (as `team_jobs.avoid_worker`).
    pub fn key(&self) -> String {
        match self {
            Self::Account(id) => format!("account:{id}"),
            Self::Agent(id) => format!("agent:{id}"),
        }
    }
}

/// A worker and its name as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamMemberName {
    pub worker: TeamMemberRef,
    pub name: String,
}

/// `crew.memberImage`: a member's picture, `null` when its avatar is not one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamRoleImage {
    /// The version the member's `avatar` names once these bytes are current.
    pub version: String,
    /// A PNG as a `data:` URL.
    pub data_url: String,
}

impl std::fmt::Debug for TeamRoleImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TeamRoleImage")
            .field("version", &self.version)
            .field("encoded_bytes", &self.data_url.len())
            .finish()
    }
}

/// Who did something either may do: the person in the app, or 駕駛員 with its tools (who landed a
/// goal, who decided a lineup proposal).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamActor {
    /// The person, in the app or `cm`.
    #[default]
    User,
    /// The goal's 駕駛員, with its tools.
    Lead,
    /// A plugin, by its own calls (`docs/plugins.md`): neither the person nor 駕駛員. Which one
    /// is beside it, as a [`PluginActor`].
    Plugin,
}

impl TeamActor {
    pub fn is_user(&self) -> bool {
        *self == Self::User
    }
}

/// A plugin that did something in the crew, as the store named it when it did: it still reads
/// so once the plugin is renamed or removed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginActor {
    /// Its id in the store.
    pub id: String,
    /// The name its programs know it by.
    pub slug: String,
    /// Its name, from its signed manifest.
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_a_letter_and_five_characters() {
        assert!(is_team_id("g7k2ab"));
        assert!(is_goal_id("o7k2ab"));
        assert!(is_role_id("coding") && is_role_id("r7k2ab"));
        for id in ["", "g", "g7k2a", "g7k2abc", "G7K2AB", "g7k2a/", "o7k2ab"] {
            assert!(!is_team_id(id), "{id}");
        }
        assert!(!is_role_id("../etc"));
    }

    #[test]
    fn a_member_names_its_worker_one_way() {
        let worker: TeamMemberRef = serde_json::from_str(r#"{"agent":"a7k2"}"#).unwrap();
        assert_eq!(worker.key(), "agent:a7k2");
        assert!(
            serde_json::from_str::<TeamRoleAvatar>(
                r#"{"kind":"icon","icon":"code","color":"blue","x":1}"#
            )
            .is_err()
        );
    }
}
