//! [`PushMessage`]: what a push notification says, in parts that the phone words in its own
//! language. It is laid out in the same frame as [`PushNotification`](super::PushNotification),
//! whose eight fields it keeps with the same meaning, so that a phone reading only those still
//! shows a newer computer's notifications.

use std::fmt;

use cm_chat_proto::{CardWords, Provider};

use super::crew::PushCrew;
use super::envelope::computer_of_collapse_id;
use super::fields::{ACTION_ALLOW, ACTION_DENY};
use crate::api::{NotificationKind, reads_as_written};
use crate::pairing::ComputerId;

/// How long after it was made a quiet notification may still come quietly, in milliseconds. One
/// that comes later was held up on its way, and what rang instead of it may have been too.
const QUIET_FOR_MILLIS: u64 = 60_000;

/// What a notification is about. A reader of only [`PushNotification`](super::PushNotification)
/// sees an approval, a question and a plan review as [`PushKind::NeedsYou`](super::PushKind).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PushMessageKind {
    /// Claude asks to use a tool. The message names the card to answer.
    Approval,
    /// Claude asks one or more questions. The message names the card.
    Question,
    /// Claude wants its plan reviewed. The message names the card.
    PlanReview,
    /// Claude waits for the person for something this version does not break down, such as a
    /// dialog in the computer's terminal or a kind of waiting a newer computer added: show the
    /// fallback line.
    NeedsYou,
    /// A turn ended.
    Finished,
    /// A turn failed, or Claude stopped running.
    Failed,
    /// Takes down the notification with the same collapse id; shows nothing.
    Withdraw,
    /// An account reached the limit of one of its usage windows. The message names the window
    /// and when it resets; its title is the account's name.
    QuotaReached,
    /// An account whose limit was reached may work again; it replaces the notification that
    /// said so. Its title is the account's name.
    QuotaRestored,
    /// A task of 協作 needs the person: to answer its member's question, above all. Its title is
    /// the task's, and [`PushMessage::crew`] names the task, the member and what it needs.
    CrewTask,
    /// A goal of 協作 itself waits for the person. Its title is the goal's.
    CrewGoal,
    /// A worker of 協作 cannot work at all until the person does something. Its title is the
    /// worker's name.
    CrewWorker,
    /// 駕駛員 finished the turn that read the person's message. Its title is the goal's.
    CrewReply,
    /// A kind a newer computer added, by its code: show the title and the fallback line.
    Other(u8),
}

impl PushMessageKind {
    /// Whether a notification of this kind names a card, and the conversation it is in.
    pub fn has_card(self) -> bool {
        matches!(self, Self::Approval | Self::Question | Self::PlanReview)
    }

    /// The switch in the phone's notification preferences that turns this kind off. Withdrawals
    /// and kinds newer than this version have none.
    pub fn preference(self) -> Option<NotificationKind> {
        match self {
            Self::Approval
            | Self::Question
            | Self::PlanReview
            | Self::NeedsYou
            | Self::CrewTask
            | Self::CrewGoal
            | Self::CrewWorker => Some(NotificationKind::NeedsYou),
            Self::Finished | Self::CrewReply => Some(NotificationKind::Finished),
            Self::Failed => Some(NotificationKind::Failed),
            Self::QuotaReached => Some(NotificationKind::QuotaReached),
            Self::QuotaRestored => Some(NotificationKind::QuotaRestored),
            Self::Withdraw | Self::Other(_) => None,
        }
    }

    /// Whether a notification of this kind waits for the person to do something: only such a one
    /// may be [quiet](PushMessage::is_quiet).
    pub fn needs_person(self) -> bool {
        self.preference() == Some(NotificationKind::NeedsYou)
    }

    /// Whether a notification of this kind is about an account's usage, and names its window.
    pub fn is_quota(self) -> bool {
        matches!(self, Self::QuotaReached | Self::QuotaRestored)
    }
}

/// Which usage window a quota notification is about, and when it resets. Not detail: it is
/// what the notification says, so it comes whatever the phone's preferences.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PushQuota {
    /// Claude Code's name for the window, such as `five_hour` or `seven_day_opus`.
    pub window: String,
    /// When the account may work again, in milliseconds; with a reached limit, when known.
    pub until_millis: Option<u64>,
}

impl PushQuota {
    pub fn new(window: impl Into<String>, until_millis: Option<u64>) -> Self {
        Self {
            window: window.into(),
            until_millis,
        }
    }
}

/// One text of a notification: one line, with nothing in it that could disguise it, at most its
/// field's limit in [`push_limits`](crate::push_limits).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PushText {
    pub text: String,
    /// The computer cut it to fit: show a mark of the phone's choosing after it.
    pub is_cut: bool,
}

/// What a notification says beyond its kind and its conversation. The computer sends it only to
/// a phone whose preferences ask for detail.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PushMessageDetail {
    /// An approval's: what would run or be acted on, the tool, and Claude's reason. `tool` and
    /// `explanation` may be empty; `command` never is. With a member's command
    /// ([`PushCrewNeed::Command`](super::PushCrewNeed::Command)) it is the command alone, and all
    /// of it: nothing the member said of it comes along.
    Command {
        tool: PushText,
        command: PushText,
        explanation: PushText,
    },
    /// A question card's, or a task's of 協作 (one): how many questions it asks, at least one,
    /// and the first.
    Question { count: u8, first: PushText },
    /// Why a turn failed, in one line.
    Error { reason: PushText },
    /// What a finished turn, or 駕駛員's answer, came to, in one line.
    Line { text: PushText },
}

/// What a notification may do without opening the app; opening the conversation it is about is
/// always there. The phone asks for the device to be unlocked before 允許.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct PushActions {
    /// 允許. Only for an approval that names its card, or a member's command that names its
    /// question, and says the whole command.
    pub allow: bool,
    /// 拒絕. Only for an approval that names its card, or a member's command that names its
    /// question.
    pub deny: bool,
}

impl PushMessageDetail {
    /// Whether it is a member's command as a notification says one: the whole of it, which a
    /// screen draws [as it is written](reads_as_written), and nothing beside it.
    pub(super) fn is_members_command(&self) -> bool {
        let Self::Command {
            tool,
            command,
            explanation,
        } = self
        else {
            return false;
        };
        !command.text.is_empty()
            && !command.is_cut
            && reads_as_written(&command.text)
            && [tool, explanation]
                .iter()
                .all(|said| **said == PushText::default())
    }
}

impl PushActions {
    pub const NONE: Self = Self {
        allow: false,
        deny: false,
    };

    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }

    pub(super) fn bits(self) -> u8 {
        let bit = |on: bool, bit: u8| if on { bit } else { 0 };
        bit(self.allow, ACTION_ALLOW) | bit(self.deny, ACTION_DENY)
    }

    /// Bits a newer computer added mean nothing here.
    pub(super) fn from_bits(bits: u8) -> Self {
        Self {
            allow: bits & ACTION_ALLOW != 0,
            deny: bits & ACTION_DENY != 0,
        }
    }

    pub(super) fn within(self, ceiling: Self) -> Self {
        Self {
            allow: self.allow && ceiling.allow,
            deny: self.deny && ceiling.deny,
        }
    }
}

/// One notification, as the computer seals it for one phone and the phone opens it.
///
/// Build it with [`PushMessage::build`], seal it with [`PushMessage::seal`], and open it on the
/// phone with [`PushKeyRing::open_message`](crate::PushKeyRing::open_message). Its `Debug`
/// output leaves out everything it says.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PushMessage {
    pub kind: PushMessageKind,
    /// Must be the computer the push's collapse id names.
    pub computer: ComputerId,
    /// The account's UUID; all zeros with a notification of 協作 about no account.
    pub account: [u8; 16],
    /// The conversation's: Claude Code's session id as a UUID. Always there with a card.
    pub conversation: Option<[u8; 16]>,
    /// Whose agent it speaks of: the conversation's, the one that led or worked for 協作, or
    /// whose usage it is. Claude where the computer says nothing, as an older one never does.
    pub provider: Provider,
    /// The card to answer, with every kind that [has one](PushMessageKind::has_card).
    pub card: Option<String>,
    /// The conversation's title; may be empty.
    pub title: PushText,
    pub detail: Option<PushMessageDetail>,
    /// What of the detail is in the computer's own words, line by line and by its code, as on
    /// the card (`docs/daemon-chat/push-format.md`): the phone says it in its own language, and
    /// shows a line's `text` for a code it does not know. The lines without a `place` are, in
    /// their order, all of an approval's explanation, or how the first question begins; the one
    /// with `subject` is the command. Empty where there are none, or no room for them: the
    /// detail is shown as it is.
    pub words: Vec<CardWords>,
    /// With a quota kind, the window it is about.
    pub quota: Option<PushQuota>,
    /// With a kind of 協作, what it is about.
    pub crew: Option<PushCrew>,
    /// What the computer lets this notification offer. Read through
    /// [`actions_to_offer`](Self::actions_to_offer).
    pub actions: PushActions,
    /// One line in the phone's language, for a phone that cannot word the kind itself: always
    /// [`NeedsYou`](PushMessageKind::NeedsYou) and [`Other`](PushMessageKind::Other), and on a
    /// phone that reads only [`PushNotification`](super::PushNotification) every kind. It says
    /// no more than the detail the phone asked for. Empty in a withdrawal.
    pub fallback: String,
    /// `<computer>.<tag>`: see [`push_collapse_id`](crate::push_collapse_id). A newer
    /// notification with the same one replaces an older one.
    pub collapse_id: String,
    /// When the computer sealed it. With the collapse id it lets the phone drop a replayed or a
    /// stale notification; both are inside the seal.
    pub created_at_millis: u64,
    /// The phone's Live Activity was to ring for it already, so it is to join the others without
    /// a sound or a banner: read it through [`stays_quiet`](Self::stays_quiet). Only for a kind
    /// that [needs the person](PushMessageKind::needs_person), and only to a phone given
    /// [`QuickApprove`](crate::api::PhoneFeature::QuickApprove).
    pub is_quiet: bool,
}

impl PushMessage {
    /// Whether the phone is to show it without a sound or a banner, as it comes at `now_millis`:
    /// it says so, and it was not held up on its way. Where the two clocks are further apart than
    /// that, it rings: once too often rather than never.
    pub fn stays_quiet(&self, now_millis: u64) -> bool {
        self.is_quiet && now_millis.abs_diff(self.created_at_millis) <= QUIET_FOR_MILLIS
    }

    /// Whether it asks to approve a member's command, and names its question.
    pub(super) fn asks_command(&self) -> bool {
        self.kind == PushMessageKind::CrewTask
            && self.crew.as_ref().is_some_and(PushCrew::asks_command)
    }

    /// Whether `collapse_id`, which the push carried in the clear, is this message's own and
    /// names its computer. The phone drops a push for which it is not: the relay server or the
    /// push service may have swapped it.
    pub fn matches_collapse_id(&self, collapse_id: &str) -> bool {
        self.collapse_id == collapse_id
            && computer_of_collapse_id(collapse_id).is_ok_and(|computer| computer == self.computer)
    }

    /// What to offer on the notification, given whether the phone shows its detail: 允許 only
    /// beside the command it approves, so never once the phone hides the detail, whatever the
    /// computer knew of that choice. Never more than [`actions`](Self::actions).
    pub fn actions_to_offer(&self, shows_detail: bool) -> PushActions {
        let actions = self.actions.within(self.ceiling());
        PushActions {
            allow: actions.allow && shows_detail,
            deny: actions.deny,
        }
    }

    /// The most a notification like this may offer: 拒絕 for an approval that names its card in
    /// its conversation, and 允許 too when it says the whole command, the whole tool name and the
    /// whole explanation: nothing of the call is left unread. The same for a member's command that
    /// names its question, which has neither of the other two.
    pub(super) fn ceiling(&self) -> PushActions {
        if self.asks_command() {
            let detail = self.detail.as_ref();
            return PushActions {
                allow: detail.is_some_and(PushMessageDetail::is_members_command),
                deny: true,
            };
        }
        let answers = self.kind == PushMessageKind::Approval
            && self.card.is_some()
            && self.conversation.is_some();
        let says_command = matches!(
            &self.detail,
            Some(PushMessageDetail::Command { tool, command, explanation })
                if !command.text.is_empty()
                    && !command.is_cut
                    && !tool.is_cut
                    && !explanation.is_cut
        );
        PushActions {
            allow: answers && says_command,
            deny: answers,
        }
    }
}

impl fmt::Debug for PushMessage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PushMessage")
            .field("kind", &self.kind)
            .field("detail", &self.detail)
            .field("actions", &self.actions)
            .field("is_quiet", &self.is_quiet)
            .field("created_at_millis", &self.created_at_millis)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for PushText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PushText")
            .field("is_cut", &self.is_cut)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for PushMessageDetail {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Command { .. } => "Command(..)",
            Self::Question { .. } => "Question(..)",
            Self::Error { .. } => "Error(..)",
            Self::Line { .. } => "Line(..)",
        })
    }
}
