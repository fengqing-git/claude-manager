use serde::{Deserialize, Serialize};

/// `push.setPrefs`: which notifications this phone wants and how they read. The phone sends it
/// on every connection. Until it has, the computer goes by [`NotificationPrefs::new`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationPrefs {
    /// A language tag such as `zh-Hant-TW`, for the line the computer writes.
    pub language: String,
    /// Whether a notification says what is asked, such as the command to approve; off, it
    /// names only the kind and the conversation.
    pub is_detailed: bool,
    pub kinds: Vec<NotificationKind>,
}

/// Each kind is strict: a newer phone sends one only to a computer that lists it. The quota
/// kinds go only to a computer whose methods include `accounts.overview`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotificationKind {
    /// Claude waits for an approval, an answer or a plan review.
    NeedsYou,
    Finished,
    Failed,
    /// An account reached the limit of one of its usage windows.
    QuotaReached,
    /// An account whose limit was reached may work again.
    QuotaRestored,
}

impl NotificationKind {
    /// The kinds every computer takes.
    pub const ALL: &[NotificationKind] = &[Self::NeedsYou, Self::Finished, Self::Failed];
    /// The kinds a computer that serves `accounts.overview` takes as well.
    pub const QUOTA: &[NotificationKind] = &[Self::QuotaReached, Self::QuotaRestored];
}

impl NotificationPrefs {
    /// With detail, of every kind.
    pub fn new(language: impl Into<String>) -> Self {
        Self {
            language: language.into(),
            is_detailed: true,
            kinds: NotificationKind::ALL.to_vec(),
        }
    }

    pub fn wants(&self, kind: NotificationKind) -> bool {
        self.kinds.contains(&kind)
    }
}
