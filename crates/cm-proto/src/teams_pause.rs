//! One switch that pauses all 協作 work (`crew.pauseAll`, `docs/crew.md`〈暫停〉).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::teams::PluginActor;

/// Whether all 協作 work is paused (`crew.pauseState`, the `crew.pauseState` event).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamsPauseState {
    pub paused: bool,
    /// When it was paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub since: Option<Timestamp>,
    /// The plugin that paused it; absent: the person did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plugin: Option<PluginActor>,
    /// Tasks it paused, pausing or paused now.
    pub held: u32,
    /// Tasks that wait only because of it.
    pub waiting: u32,
}
