//! What each worker is good at and what it costs (能力檔案), and how much usage it has left as
//! the scheduler estimates it (`docs/team-dispatch.md`〈資料〉). Defaults come from the engine
//! and the model family in one table here; the person may override strengths and cost per
//! worker. `tests/fixtures/dispatch_defaults.json` holds the table for the app.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::teams::{TeamMemberRef, TeamRolePreset};
use crate::teams_dispatch::{CostTier, TeamDispatchPolicy, WorkKind, WorkPlatform, WorkerEngine};

/// The defaults a worker's profile starts from: its engine, and for Claude its model family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ProfileClass {
    /// Opus or Fable, and a Claude whose model is not known (its own default).
    ClaudeOpus,
    ClaudeSonnet,
    ClaudeHaiku,
    Codex,
    Gemini,
    Antigravity,
    /// Custom programs and catalog CLIs: no strengths until the person gives some.
    General,
}

impl ProfileClass {
    pub const ALL: [Self; 7] = [
        Self::ClaudeOpus,
        Self::ClaudeSonnet,
        Self::ClaudeHaiku,
        Self::Codex,
        Self::Gemini,
        Self::Antigravity,
        Self::General,
    ];

    /// The class of a worker of `engine` running `model` (its id as the worker takes it;
    /// `None` for its own default).
    pub fn of(engine: WorkerEngine, model: Option<&str>) -> Self {
        match engine {
            WorkerEngine::Claude => {
                let model = model.unwrap_or_default().to_ascii_lowercase();
                if model.contains("haiku") {
                    Self::ClaudeHaiku
                } else if model.contains("sonnet") {
                    Self::ClaudeSonnet
                } else {
                    Self::ClaudeOpus
                }
            }
            WorkerEngine::Codex => Self::Codex,
            WorkerEngine::Gemini => Self::Gemini,
            WorkerEngine::Antigravity => Self::Antigravity,
            WorkerEngine::Other => Self::General,
        }
    }

    /// The strengths a worker of this class starts with, strongest first.
    pub fn strengths(self) -> &'static [WorkKind] {
        use WorkKind as Kind;
        match self {
            Self::ClaudeOpus => &[
                Kind::Architecture,
                Kind::UiDesign,
                Kind::Frontend,
                Kind::Review,
                Kind::Debugging,
            ],
            Self::ClaudeSonnet => &[Kind::Backend, Kind::Frontend, Kind::Testing, Kind::Docs],
            Self::ClaudeHaiku => &[Kind::Chores],
            Self::Codex => &[
                Kind::Algorithm,
                Kind::Performance,
                Kind::Backend,
                Kind::Systems,
            ],
            Self::Gemini | Self::Antigravity => {
                &[Kind::Chores, Kind::Bulk, Kind::Data, Kind::LongContext]
            }
            Self::General => &[],
        }
    }

    pub fn cost(self) -> CostTier {
        match self {
            Self::ClaudeOpus => CostTier::High,
            Self::ClaudeSonnet | Self::Codex | Self::General => CostTier::Medium,
            Self::ClaudeHaiku | Self::Gemini | Self::Antigravity => CostTier::Low,
        }
    }
}

impl TeamRolePreset {
    /// The kinds a preset role covers until the person changes them; each kind is covered by
    /// exactly one preset.
    pub fn default_kinds(self) -> &'static [WorkKind] {
        use WorkKind as Kind;
        match self {
            Self::Lead => &[],
            Self::Research => &[Kind::Research, Kind::LongContext, Kind::Data],
            Self::Product => &[Kind::Planning],
            Self::Architecture => &[Kind::Architecture],
            Self::UiDesign => &[Kind::UiDesign],
            Self::Coding => &[
                Kind::Algorithm,
                Kind::Performance,
                Kind::Backend,
                Kind::Systems,
                Kind::Frontend,
                Kind::Chores,
                Kind::Bulk,
            ],
            Self::CodeReview => &[Kind::Review],
            Self::Testing => &[Kind::Testing],
            Self::Debugging => &[Kind::Debugging],
            Self::Acceptance => &[Kind::Acceptance],
            Self::Operations => &[Kind::Devops],
            Self::Docs => &[Kind::Docs],
        }
    }
}

/// The person's own setting for a worker's profile, in every team; `None` keeps the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamProfileCustom {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub strengths: Option<Vec<WorkKind>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cost: Option<CostTier>,
}

/// One worker's profile (`teams.profiles`, the `teams.profiles` event): every account and
/// agent on this computer, members or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamWorkerProfile {
    pub worker: TeamMemberRef,
    pub name: String,
    pub engine: WorkerEngine,
    /// From its own default model; an assignment with a model of its own scores by that
    /// model's class unless `custom` sets strengths or cost.
    pub class: ProfileClass,
    /// In effect: `custom`'s, else the class's.
    pub strengths: Vec<WorkKind>,
    pub cost: CostTier,
    /// Where its program runs: an account in its Linux, an agent on this computer.
    pub runs_on: WorkPlatform,
    /// What it can build and test for: an account also this computer's platform when its
    /// builds run here (`buildPlace: host`).
    pub platforms: Vec<WorkPlatform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub custom: Option<TeamProfileCustom>,
}

/// Parameters of `teams.setProfile`: replaces the person's setting for `worker`; a field left
/// out goes back to the default, and both left out remove the setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamWorkerProfile {
    pub worker: TeamMemberRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub strengths: Option<Vec<WorkKind>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cost: Option<CostTier>,
}

/// What an estimate of usage left rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamQuotaBasis {
    /// An account's Claude Code said how much it used.
    Reading,
    /// An agent's usage limits of the last 7 days.
    RecentLimits,
    /// Nothing is known yet.
    Unknown,
}

/// How much usage a worker has left, as the scheduler scores it (`TeamWorkerView::quota`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamQuotaEstimate {
    /// 0–100.
    pub left_percent: u8,
    pub basis: TeamQuotaBasis,
    /// Its latest usage limit, within the last 7 days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_limit_at: Option<Timestamp>,
    /// When that limit reset or resets, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub resets_at: Option<Timestamp>,
    /// Limits reached in the last 7 days.
    #[serde(default)]
    pub limits_this_week: u32,
}

/// The default tables as the app reads them from `tests/fixtures/dispatch_defaults.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchDefaults {
    pub classes: Vec<ClassDefaults>,
    pub preset_kinds: Vec<PresetKinds>,
    /// [`WorkKind::related`] for every kind.
    pub related: Vec<RelatedKinds>,
    /// What a team's dispatch policy is when a daemon older than dispatch does not say.
    pub policy: TeamDispatchPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedKinds {
    pub kind: WorkKind,
    pub related: Vec<WorkKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassDefaults {
    pub class: ProfileClass,
    pub strengths: Vec<WorkKind>,
    pub cost: CostTier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetKinds {
    pub preset: TeamRolePreset,
    pub kinds: Vec<WorkKind>,
}

pub fn dispatch_defaults() -> DispatchDefaults {
    DispatchDefaults {
        classes: ProfileClass::ALL
            .into_iter()
            .map(|class| ClassDefaults {
                class,
                strengths: class.strengths().to_vec(),
                cost: class.cost(),
            })
            .collect(),
        preset_kinds: TeamRolePreset::ALL
            .into_iter()
            .map(|preset| PresetKinds {
                preset,
                kinds: preset.default_kinds().to_vec(),
            })
            .collect(),
        related: WorkKind::ALL
            .into_iter()
            .map(|kind| RelatedKinds {
                kind,
                related: kind.related().to_vec(),
            })
            .collect(),
        policy: TeamDispatchPolicy::default(),
    }
}
