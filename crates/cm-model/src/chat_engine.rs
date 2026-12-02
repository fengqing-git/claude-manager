//! Which engine runs a chat tab's conversation (`docs/daemon-chat/stage2.md`).

use serde::{Deserialize, Serialize};

/// Who runs a chat host's conversation. Every chat tab starts on the daemon's engine
/// (`chat.start`); `app` names only a host no runner took yet, or one an earlier version
/// started on the app's own engine (stage 1). A host never changes engine on the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChatEngine {
    App,
    Daemon,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_engine_as_written() {
        assert_eq!(serde_json::to_string(&ChatEngine::App).unwrap(), "\"app\"");
        assert_eq!(
            serde_json::from_str::<ChatEngine>("\"daemon\"").unwrap(),
            ChatEngine::Daemon
        );
        assert!(serde_json::from_str::<ChatEngine>("\"both\"").is_err());
    }
}
