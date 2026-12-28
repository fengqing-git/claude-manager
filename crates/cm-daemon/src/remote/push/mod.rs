//! Notifications to the paired phones (remote.md, 通知): when to push ([`policy`]), how often
//! ([`pace`]), what they say ([`words`], [`allow`]), the tag that ties a notification to its
//! conversation ([`collapse`]) and the server's push call ([`send`]). The subsystem's task
//! drives it (`actor/push.rs`); everything here is plain state.

pub(crate) mod allow;
pub(crate) mod collapse;
pub(crate) mod crew;
pub(crate) mod crew_alerts;
pub(crate) mod crew_decisions;
pub(crate) mod crew_follow;
pub(crate) mod crew_news;
pub(crate) mod crew_said;
pub(crate) mod crew_told;
pub(crate) mod crew_words;
pub(crate) mod desk;
pub(crate) mod made;
pub(crate) mod pace;
pub(crate) mod policy;
pub(crate) mod quota_words;
pub(crate) mod send;
pub(crate) mod words;

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::time::Duration;

use cm_chat_proto::{ChatListEntry, ChatRef};
use tokio::time::Instant;

use self::crew_told::Owed;
use crate::remote::secrets::PhoneId;

/// A push key older than this is replaced in the phone's next session.
pub(crate) const PUSH_KEY_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Whether the person at the computer is looking at a conversation (decision 3B: the app
/// shows it, and the keyboard or mouse moved within two minutes), which holds back news of a
/// turn but not a conversation that needs them; the daemon's is [`desk::AtDesk`].
pub(crate) trait Desk: Send + Sync {
    fn is_watching(&self, chat: &ChatRef) -> bool;
}

/// Nobody is at the desk, so nothing is held back.
#[cfg(test)]
pub(crate) struct Away;

#[cfg(test)]
impl Desk for Away {
    fn is_watching(&self, _chat: &ChatRef) -> bool {
        false
    }
}

/// What a notification will be about once it may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    NeedsYou,
    Finished,
    Failed,
    Withdraw,
}

/// How a notification of something that needs the person comes to a phone.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) enum Ringing {
    /// Yet to be settled: where the phone's Live Activity may ring for it, that is asked first
    /// ([`crate::remote::live::alert`]).
    #[default]
    Unsettled,
    /// The phone had its day's notifications ([`pace`]): its Live Activity rings alone, or
    /// nothing does.
    LiveOnly,
    /// The Live Activity rang for what this is about ([`about_question`], [`about_need`]):
    /// without a sound.
    Quiet(String),
    /// With a sound of its own.
    Aloud(String),
}

impl Ringing {
    /// What it was settled for; nothing before it is.
    pub(crate) fn about(&self) -> Option<&str> {
        match self {
            Self::Unsettled | Self::LiveOnly => None,
            Self::Quiet(about) | Self::Aloud(about) => Some(about),
        }
    }
}

/// Leaves out what it is about.
impl fmt::Debug for Ringing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Unsettled => "Unsettled",
            Self::LiveOnly => "LiveOnly",
            Self::Quiet(_) => "Quiet",
            Self::Aloud(_) => "Aloud",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pending {
    pub(crate) chat: ChatRef,
    pub(crate) trigger: Trigger,
    pub(crate) ringing: Ringing,
}

/// A notification of 協作: to be told, or taken down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CrewPending {
    pub(crate) subject: crew::Subject,
    pub(crate) is_withdrawal: bool,
    pub(crate) ringing: Ringing,
}

/// What waits for a phone's turn, or for its Live Activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Held {
    Chat(Pending),
    Crew(CrewPending),
}

impl Held {
    /// The same, to come as `ringing` says.
    pub(crate) fn with_ringing(mut self, ringing: Ringing) -> Self {
        match &mut self {
            Self::Chat(pending) => pending.ringing = ringing,
            Self::Crew(pending) => pending.ringing = ringing,
        }
        self
    }

    pub(crate) fn ringing(&self) -> &Ringing {
        match self {
            Self::Chat(pending) => &pending.ringing,
            Self::Crew(pending) => &pending.ringing,
        }
    }

    /// Whether a phone's Live Activity shows what it is about where that needs the person, and
    /// may ring for it: an account that cannot work, or a warning, is no work.
    pub(crate) fn is_of_work(&self) -> bool {
        use crew::Subject;
        let Self::Crew(pending) = self else {
            return true;
        };
        !matches!(pending.subject, Subject::Worker(_) | Subject::Alert(_))
    }

    /// Whether it asks the person a question, as far as this tells.
    fn is_question(&self) -> bool {
        match self {
            Self::Chat(pending) => pending.trigger == Trigger::NeedsYou,
            Self::Crew(pending) => {
                !pending.is_withdrawal && matches!(pending.subject, crew::Subject::Task(_))
            }
        }
    }
}

/// What a notification is about: the card or the question with the id `id`.
pub(crate) fn about_question(id: &str) -> String {
    format!("{QUESTION}{id}")
}

/// What one is about that names neither: the kind of need.
pub(crate) fn about_need(need: &str) -> String {
    format!("need:{need}")
}

/// That a conversation needs the person for what has no card, such as a dialog in its terminal.
pub(crate) const CONVERSATION: &str = "conversation";

const QUESTION: &str = "question:";
/// How long the question last told under a tag is known.
const KNOWS_QUESTION_FOR: Duration = Duration::from_secs(60 * 60);

/// The notifications' state in the subsystem's task.
#[derive(Default)]
pub(crate) struct Pushes {
    pub(crate) policy: policy::Policy,
    pub(crate) crew: crew::CrewPolicy,
    pub(crate) throttle: pace::Throttle<String, Held>,
    /// The open conversations' entries, for their titles.
    pub(crate) entries: HashMap<ChatRef, ChatListEntry>,
    /// The phones each collapse tag's notification went to, so a withdrawal reaches them only,
    /// and the number of the last one.
    pub(crate) delivered: HashMap<String, HashMap<PhoneId, u64>>,
    /// The number of the last notification handed to the server.
    number: u64,
    /// The card or question last told under each of a phone's tags, and when.
    asked: HashMap<(PhoneId, String), (String, Instant)>,
    pub(crate) made: made::Made,
    /// What [`Self::owed`] said as it was last kept.
    pub(crate) owed: BTreeSet<Owed>,
    /// Refusals since the last report, by the server's code.
    pub(crate) refused: HashMap<&'static str, u32>,
}

impl Pushes {
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        [
            self.policy.next_deadline(),
            self.crew.next_deadline(),
            self.throttle.next_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The next notification's number: the server's word on it comes back with that.
    pub(crate) fn next_number(&mut self) -> u64 {
        self.number += 1;
        self.number
    }

    /// Whether the notification `number` is the last that went to `phone` under `tag`.
    pub(crate) fn is_last(&self, phone: PhoneId, tag: &str, number: u64) -> bool {
        let phones = self.delivered.get(tag);
        phones.and_then(|phones| phones.get(&phone)) == Some(&number)
    }

    /// `phone` is told of what `about` says under `tag`.
    pub(crate) fn told(&mut self, phone: PhoneId, tag: &str, about: &str, now: Instant) {
        self.asked
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < KNOWS_QUESTION_FOR);
        if about.starts_with(QUESTION) {
            self.asked
                .insert((phone, tag.to_owned()), (about.to_owned(), now));
        }
    }

    /// Takes out what waits for `phone`'s turn under `tag`, to go at once, where it asks another
    /// question than was last told there: whoever asks one had the last one's answer first, so
    /// the person sets the pace themselves.
    pub(crate) fn next_question(
        &mut self,
        phone: PhoneId,
        tag: &str,
        about: &str,
        now: Instant,
    ) -> Option<Held> {
        let slot = (phone, tag.to_owned());
        let is_next = about.starts_with(QUESTION)
            && self.asked.get(&slot).is_none_or(|(last, _)| last != about)
            && self
                .throttle
                .held(phone, &slot.1)
                .is_some_and(Held::is_question);
        if !is_next {
            return None;
        }
        self.throttle.let_go(phone, &slot.1, now)
    }

    /// What of 協作 counts as told and still waits for a phone's turn: it would be lost with the
    /// daemon.
    pub(crate) fn owed(&self) -> BTreeSet<Owed> {
        let of = |(phone, held): (PhoneId, &Held)| match held {
            Held::Crew(pending) if !pending.is_withdrawal => {
                pending.subject.kept_as()?;
                Some(Owed {
                    phone,
                    subject: pending.subject.clone(),
                    about: held.ringing().about().unwrap_or_default().to_owned(),
                })
            }
            _ => None,
        };
        self.throttle.all_held().filter_map(of).collect()
    }

    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.throttle.forget(phone);
        self.asked.retain(|(asked, _), _| *asked != phone);
        self.made.forget(phone);
        for phones in self.delivered.values_mut() {
            phones.remove(&phone);
        }
        self.delivered.retain(|_, phones| !phones.is_empty());
    }
}
