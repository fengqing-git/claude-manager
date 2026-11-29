//! Role-based teams (團隊): each team has roles (角色) with members (成員), accounts or agents
//! on this computer, and its own 監工 main conversations. Tasks go to a role; the scheduler
//! picks the member. See `docs/role-teams.md`.

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::avatar::AvatarCrop;

/// Most teams on this computer.
pub const MAX_TEAMS: usize = 64;
/// Longest team name, in characters.
pub const MAX_TEAM_NAME_CHARS: usize = 64;
/// Most project folders one team has.
pub const MAX_TEAM_FOLDERS: usize = 16;
/// Most roles one team has, 監工 included.
pub const MAX_TEAM_ROLES: usize = 32;
/// Longest role name, in characters.
pub const MAX_ROLE_NAME_CHARS: usize = 32;
/// Longest duty description (職責說明), in bytes; it goes into every member's instructions.
pub const MAX_ROLE_DUTY_BYTES: usize = 4 * 1024;
/// Most characters of a text avatar (a monogram such as `監` or `UI`).
pub const MAX_ROLE_MONOGRAM_CHARS: usize = 2;
/// Most members one role has.
pub const MAX_ROLE_MEMBERS: usize = 32;
/// Highest concurrency of one assignment (a member in one role of one team).
pub const MAX_MEMBER_CONCURRENCY: u32 = 1024;
/// Longest team memory (團隊記憶), in bytes.
pub const MAX_TEAM_MEMORY_BYTES: usize = 32 * 1024;
/// Consecutive failed runs on one member after which its task goes to the next member.
pub const DEFAULT_FAILURES_BEFORE_SWITCH: u8 = 3;
pub const MAX_FAILURES_BEFORE_SWITCH: u8 = 10;
/// The role every team has and nobody may remove: its members run the main conversations.
pub const LEAD_ROLE: &str = "lead";

/// Whether `id` is a team id: `g` and five lowercase letters or digits.
pub fn is_team_id(id: &str) -> bool {
    is_short_id(id, b'g')
}

/// Whether `id` is a goal id: `o` and five lowercase letters or digits.
pub fn is_goal_id(id: &str) -> bool {
    is_short_id(id, b'o')
}

/// Whether `id` is a role id: a preset's (`coding`) or a role the person added (`r` and five
/// lowercase letters or digits). Safe in file names.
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

/// One team, whole: the `teams.changed` event and what every `teams.*` change answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Team {
    /// See [`is_team_id`].
    pub id: String,
    /// `None` for a team made from an account's old 協作 that the person has not renamed: it
    /// is called after `from_account` (「Work 的團隊」), in the interface's language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    /// The account whose old 協作 setting became this team (`docs/role-teams.md`〈舊資料〉).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub from_account: Option<InstanceId>,
    /// The project folders, paths on this computer inside shared folders; the first is where
    /// the main conversations start.
    pub folders: Vec<String>,
    pub rules: TeamRules,
    /// 開工／暫停: while off, no waiting task starts; running ones go on.
    pub factory_running: bool,
    /// In the person's order, 監工 ([`LEAD_ROLE`]) first.
    pub roles: Vec<TeamRole>,
    /// How work is routed (團隊檔案 › 調度, `docs/team-dispatch.md`); absent from a daemon
    /// older than dispatch, which routes as the defaults say.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(as = "Option<crate::TeamDispatchPolicy>", optional))]
    pub dispatch: crate::TeamDispatchPolicy,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// When a task changes hands (換人規則) in a team; a role may say otherwise for its own tasks.
/// A weekly limit always hands the task over, and 監工 always switches at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamRules {
    /// A 5-hour limit hands the task to the next member too, instead of waiting for it to
    /// reset on the same member (which keeps its conversation and costs the least).
    pub five_hour_switches: bool,
    /// After `failures_before_switch` failed runs in a row on one member (network, Linux),
    /// the next member takes over; otherwise the task fails once its tries run out.
    pub failures_switch: bool,
    /// 1–[`MAX_FAILURES_BEFORE_SWITCH`].
    pub failures_before_switch: u8,
}

impl Default for TeamRules {
    fn default() -> Self {
        Self {
            five_hour_switches: false,
            failures_switch: true,
            failures_before_switch: DEFAULT_FAILURES_BEFORE_SWITCH,
        }
    }
}

/// A role's own switching rules; `None` follows the team's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamRoleRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub five_hour_switches: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub failures_switch: Option<bool>,
}

/// The roles every new team starts with. A preset role's id is [`TeamRolePreset::id`], the same
/// in every team; its name and duty are the preset's own until the person edits them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamRolePreset {
    /// 監工: runs the main conversations, splits the work and hands it to roles.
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
            Self::Lead => LEAD_ROLE,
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

/// How a role looks: a built-in icon on a color, a monogram, or a picture the person gave.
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
    /// Set only by `teams.setRoleImage`; `teams.roleImage` fetches the picture once per
    /// version. `teams.addRole`/`teams.updateRole` take it only unchanged.
    Image { version: String },
}

/// One worker a role may hand its tasks to: an account (Claude Code in its Linux) or an agent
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

/// One assignment: a worker in one role of one team, with its own concurrency. The same
/// account or agent may be in several roles and teams, each with its own number; the
/// account's `task_limit` (and an agent's `concurrency`) caps all of them together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamMember {
    pub worker: TeamMemberRef,
    pub name: String,
    /// Tasks of this role it may run at once, 1–[`MAX_MEMBER_CONCURRENCY`]. For 監工: main
    /// conversations it may run at once.
    pub concurrency: u32,
    /// This assignment's tasks running now (starting, working, pausing); for 監工, the main
    /// conversations it runs.
    pub running: u32,
    /// The model this member's runs in this role start on, even when a task names another;
    /// `None` follows the task's choice, then the role's default, then the member's own. An
    /// account takes one of [`crate::CLAUDE_MODELS`] (the app's `ROLE_MODELS`) or of its own
    /// Claude Code's list, an agent one of `team.agentOptions`. A run under way keeps what it
    /// started with; a change applies from the next run (for 監工, the next time its program
    /// starts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    /// Likewise its reasoning effort: one of [`crate::CLAUDE_EFFORTS`] (the app's `EFFORTS`)
    /// for an account, one the model takes for an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
}

/// One role of a team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamRole {
    /// See [`is_role_id`].
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub preset: Option<TeamRolePreset>,
    /// `None`: the preset's own name, in the interface's language. Always set for a role the
    /// person added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    /// What the role does, put into its members' instructions; `None`: the preset's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub duty: Option<String>,
    pub avatar: TeamRoleAvatar,
    /// The model its tasks use unless the task or the member's assignment names one; `None`:
    /// the member's own default. Only members that run Claude Code (accounts, Claude Code
    /// agents) take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    #[serde(default)]
    pub rules: TeamRoleRules,
    /// The kinds of work it covers, its main kind first (`docs/team-dispatch.md`): the
    /// person's own when `has_own_kinds`, else the preset's ([`TeamRolePreset::default_kinds`]);
    /// none for 監工 and for a role the person added until they give some.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<crate::WorkKind>>"))]
    pub kinds: Vec<crate::WorkKind>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_own_kinds: bool,
    /// In switching order (換人順序).
    pub members: Vec<TeamMember>,
}

/// Names one team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamTarget {
    pub team: String,
}

/// Parameters of `teams.create`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewTeam {
    pub name: String,
    #[serde(default)]
    pub folders: Vec<String>,
    /// Start with the twelve preset roles (empty but 監工); without it only 監工.
    #[serde(default = "yes")]
    pub with_presets: bool,
}

fn yes() -> bool {
    true
}

/// Parameters of `teams.update`: what is given replaces what the team had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateTeam {
    pub team: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub folders: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub rules: Option<TeamRules>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub factory_running: Option<bool>,
}

/// Parameters of `teams.delete`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteTeam {
    pub team: String,
    /// Cancel its running tasks and main conversations first; without it a team that has
    /// any is refused (`busy`).
    #[serde(default)]
    pub cancel: bool,
}

/// Parameters of `teams.addRole`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewTeamRole {
    pub team: String,
    pub name: String,
    pub duty: String,
    pub avatar: TeamRoleAvatar,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    #[serde(default)]
    pub rules: TeamRoleRules,
    /// The kinds of work it covers, its main kind first; `teams.setRoleKinds` changes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<crate::WorkKind>>"))]
    pub kinds: Vec<crate::WorkKind>,
    /// The role it goes before; last when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub before: Option<String>,
}

/// Parameters of `teams.updateRole`: replaces every field but the id, the preset and the
/// members. `name`/`duty` `None` returns a preset role to the preset's own (refused for a role
/// the person added).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateTeamRole {
    pub team: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub duty: Option<String>,
    pub avatar: TeamRoleAvatar,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    #[serde(default)]
    pub rules: TeamRoleRules,
}

/// Names one role, for `teams.removeRole` and `teams.roleImage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamRoleTarget {
    pub team: String,
    pub role: String,
}

/// Parameters of `teams.moveRole`; 監工 stays first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveTeamRole {
    pub team: String,
    pub role: String,
    /// The role it goes before; last when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub before: Option<String>,
}

/// Parameters of `teams.setRoleImage`: a picture the person chose, checked and redrawn by the
/// daemon exactly as `instance.setAvatar` does (PNG, JPEG, WebP or GIF of at most
/// [`crate::MAX_AVATAR_INPUT_BYTES`], kept as a [`crate::AVATAR_SIZE`]-pixel PNG without its
/// metadata).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamRoleImage {
    pub team: String,
    pub role: String,
    /// Base64 of the file.
    pub image: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub crop: Option<AvatarCrop>,
}

impl std::fmt::Debug for SetTeamRoleImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SetTeamRoleImage")
            .field("team", &self.team)
            .field("role", &self.role)
            .field("encoded_bytes", &self.image.len())
            .field("crop", &self.crop)
            .finish()
    }
}

/// `teams.roleImage`: a role's picture, `null` when its avatar is not one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamRoleImage {
    /// The version the role's `avatar` names once these bytes are current.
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

/// One member as `teams.setMembers` takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamMemberSetting {
    pub worker: TeamMemberRef,
    pub concurrency: u32,
    /// See [`TeamMember::model`]; left out (or empty) follows the task, the role, then the
    /// member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
}

/// Parameters of `teams.setMembers`: the role's whole member list, in switching order. A
/// worker appears at most once per role. Members taken out keep the tasks they run; their
/// waiting tasks go to the others. A model or effort that is new for its member is checked
/// against what it offers (`invalid_request`, `field` and `reason`: `unknown_model`,
/// `unknown_effort`, `no_choices`, `choices_unknown`); one the assignment has already is kept
/// as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamMembers {
    pub team: String,
    pub role: String,
    pub members: Vec<TeamMemberSetting>,
}

/// Who last wrote a team's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamMemoryAuthor {
    /// The person, in the team's settings.
    User,
    /// 監工, with its `memory_write` tool.
    Lead,
}

/// A team's memory (團隊記憶): conventions, how to build and deploy, pitfalls, the person's
/// preferences. Every member reads it with its task. Never secrets: the daemon refuses text
/// that looks like a key, token or password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamMemory {
    pub team: String,
    /// Markdown, at most [`MAX_TEAM_MEMORY_BYTES`].
    pub text: String,
    /// Goes up with every change; `teams.setMemory` names the one it edits.
    pub revision: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub updated_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub updated_by: Option<TeamMemoryAuthor>,
}

/// Parameters of `teams.setMemory`: `conflict` when the memory is no longer at `revision`;
/// `invalid_request` with `reason: secret` (and `line`) when a line looks like a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamMemory {
    pub team: String,
    pub text: String,
    pub revision: u32,
}

#[cfg(test)]
#[path = "teams_tests.rs"]
mod tests;
