//! Which engine runs a chat tab's conversation (`docs/daemon-chat/stage2.md`, 遷移與回退): the
//! app's own logic as in stage 1, or the daemon's. A tab is decided once, when it starts.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::profile::Profile;
use crate::validation::ParseEnumError;

string_enum!(
    /// The person's choice in Settings › Advanced: "New conversation engine (beta)". `auto` is
    /// the build's default, unless the server turned the new engine off.
    ChatEnginePreference("chat engine") {
        Auto => "auto",
        App => "app",
        Daemon => "daemon",
    }
);

string_enum!(
    /// Which engine runs a conversation: the app's (stage 1) or the daemon's.
    ChatEngine("chat engine") {
        App => "app",
        Daemon => "daemon",
    }
);

string_enum!(
    /// What decided the engine: the person's choice, the server turning the new engine off
    /// for everyone, or the build's default.
    ChatEngineReason("chat engine reason") {
        Preference => "preference",
        Server => "server",
        Build => "build",
    }
);

/// What a release build runs when nothing else decides (待決定 1, option A, as recommended):
/// the app's engine until the differential tests and the checklist pass.
pub const RELEASE_CHAT_ENGINE: ChatEngine = ChatEngine::App;
/// What a development build runs when nothing else decides.
pub const DEVELOPMENT_CHAT_ENGINE: ChatEngine = ChatEngine::Daemon;

/// The engine for conversations that start from now on, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatEngineChoice {
    pub engine: ChatEngine,
    pub reason: ChatEngineReason,
}

#[allow(
    clippy::derivable_impls,
    reason = "string_enum! puts no attribute on a variant, so `#[default]` has no place"
)]
impl Default for ChatEnginePreference {
    fn default() -> Self {
        Self::Auto
    }
}

impl ChatEnginePreference {
    pub fn is_auto(&self) -> bool {
        *self == Self::Auto
    }

    /// Decides the engine for a conversation that starts now. `server` is the server's flag
    /// (`features.daemonChat`), absent when it did not say or could not be reached: only an
    /// explicit `false` counts, and it can only turn the daemon's engine off, even for a person
    /// who chose it. Choosing the app's engine always holds.
    pub fn choose(self, server: Option<bool>, profile: Profile) -> ChatEngineChoice {
        let choice = |engine, reason| ChatEngineChoice { engine, reason };
        match self {
            Self::App => choice(ChatEngine::App, ChatEngineReason::Preference),
            _ if server == Some(false) => choice(ChatEngine::App, ChatEngineReason::Server),
            Self::Daemon => choice(ChatEngine::Daemon, ChatEngineReason::Preference),
            Self::Auto => choice(build_default(profile), ChatEngineReason::Build),
        }
    }
}

/// The engine a build runs by default: development builds the daemon's, releases
/// [`RELEASE_CHAT_ENGINE`].
pub fn build_default(profile: Profile) -> ChatEngine {
    match profile {
        Profile::Dev => DEVELOPMENT_CHAT_ENGINE,
        Profile::Prod => RELEASE_CHAT_ENGINE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choose(
        preference: ChatEnginePreference,
        server: Option<bool>,
        profile: Profile,
    ) -> (ChatEngine, ChatEngineReason) {
        let choice = preference.choose(server, profile);
        (choice.engine, choice.reason)
    }

    #[test]
    fn releases_keep_the_apps_engine_and_development_builds_take_the_daemons() {
        use ChatEngine::{App, Daemon};
        use ChatEngineReason::Build;
        let auto = ChatEnginePreference::Auto;
        assert_eq!(choose(auto, None, Profile::Prod), (App, Build));
        assert_eq!(choose(auto, Some(true), Profile::Prod), (App, Build));
        assert_eq!(choose(auto, None, Profile::Dev), (Daemon, Build));
        assert_eq!(choose(auto, Some(true), Profile::Dev), (Daemon, Build));
    }

    #[test]
    fn the_person_chooses_and_the_server_can_only_turn_the_new_engine_off() {
        use ChatEngine::{App, Daemon};
        use ChatEngineReason::{Preference, Server};
        for profile in [Profile::Prod, Profile::Dev] {
            let daemon = ChatEnginePreference::Daemon;
            assert_eq!(choose(daemon, None, profile), (Daemon, Preference));
            assert_eq!(choose(daemon, Some(true), profile), (Daemon, Preference));
            assert_eq!(choose(daemon, Some(false), profile), (App, Server));
            let app = ChatEnginePreference::App;
            assert_eq!(choose(app, Some(true), profile), (App, Preference));
            assert_eq!(choose(app, Some(false), profile), (App, Preference));
            let auto = ChatEnginePreference::Auto;
            assert_eq!(choose(auto, Some(false), profile), (App, Server));
        }
    }

    #[test]
    fn reads_the_preference_as_written() {
        assert_eq!(
            serde_json::to_string(&ChatEnginePreference::Daemon).unwrap(),
            "\"daemon\""
        );
        assert_eq!(
            "APP".parse::<ChatEnginePreference>().unwrap(),
            ChatEnginePreference::App
        );
        assert!("both".parse::<ChatEnginePreference>().is_err());
        assert_eq!(
            serde_json::to_string(&ChatEngineReason::Server).unwrap(),
            "\"server\""
        );
    }
}
