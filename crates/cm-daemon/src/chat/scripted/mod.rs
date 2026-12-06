//! Runners for tests of the `fake` build, in place of D's: each runs the engine itself
//! (`cm_chat`'s `Conversation`) on the bridge's lines a test writes, with real timers, and
//! records what the engine asks of the world instead of doing it. Nothing is started in an
//! account. A test reaches them through `crate::testing`.

mod conversation;
mod handle;
mod runner;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::ApiError;
use serde_json::Value;

pub use conversation::ScriptedConversation;

use super::runners::{Runner, RunnerConfig, Starter};
use crate::chat_host::Host;

/// Starts scripted runners, and finds them again by their host.
#[derive(Clone, Default)]
pub struct ScriptedRunners {
    started: Arc<Mutex<HashMap<String, ScriptedConversation>>>,
}

impl ScriptedRunners {
    /// The conversation started in chat host `host`.
    pub fn conversation(&self, host: &str) -> Option<ScriptedConversation> {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(host)
            .cloned()
    }

    /// The conversation started as `chat` (by its account and session) that still runs, else
    /// the newest.
    pub fn find(&self, chat: &cm_proto::chat::ChatRef) -> Option<ScriptedConversation> {
        let started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
        started
            .values()
            .filter(|conversation| conversation.chat() == *chat)
            .max_by_key(|conversation| (!conversation.is_closed(), conversation.0.host.created_at))
            .cloned()
    }

    /// Account `instance` stopped: its conversations end with their hosts, as the daemon's runners
    /// do when their programs end with its Linux.
    pub(crate) fn account_stopped(&self, instance: cm_model::InstanceId) {
        let started: Vec<ScriptedConversation> = self
            .started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .filter(|conversation| conversation.0.host.instance == instance)
            .cloned()
            .collect();
        for conversation in started {
            conversation
                .0
                .host
                .account_ended(cm_proto::NoticeCode::InstanceStopping);
        }
    }

    /// How many runners were started.
    pub fn count(&self) -> usize {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

impl Starter for ScriptedRunners {
    fn start(&self, host: Arc<Host>, config: RunnerConfig) -> Result<Arc<dyn Runner>, ApiError> {
        let conversation = ScriptedConversation(runner::Scripted::start(host, config)?);
        let host = conversation.host();
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(host, conversation.clone());
        Ok(conversation.runner())
    }
}

/// The bridge's `ready` and `hello`, as the plugin says them, for a conversation to start with.
pub fn ready_and_hello() -> [Value; 2] {
    [
        serde_json::json!({ "type": "ready", "pluginDir": "/p", "rendezvous": "/r.json", "cli": "2.1.325", "marketplace": null }),
        serde_json::json!({ "type": "hello", "protocol": 2, "cli": "2.1.325", "model": null, "effort": null, "session": null, "plugin": "0.1.3", "tier": "user", "managed": null, "baseRef": null }),
    ]
}
