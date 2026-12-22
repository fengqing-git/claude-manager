use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The app's own notice window (`docs/daemon-chat/remote.md`〈桌面的通知小窗〉).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct NoticePreferences {
    /// Off: no cards at all, whatever the rest says.
    pub is_on: bool,
    pub needs_you: bool,
    pub finished: bool,
    pub failed: bool,
    /// Usage limits, and this computer's own troubles.
    pub computer: bool,
    pub plugins: bool,
    /// Off: a card says only which account it is about, and nothing can be answered on it.
    pub shows_content: bool,
    pub sound: bool,
    /// No cards until then; only the app's own windows change it, and it is gone once past.
    pub quiet_until: Option<Timestamp>,
}

impl Default for NoticePreferences {
    fn default() -> Self {
        Self {
            is_on: true,
            needs_you: true,
            finished: true,
            failed: true,
            computer: true,
            plugins: true,
            shows_content: true,
            sound: false,
            quiet_until: None,
        }
    }
}
