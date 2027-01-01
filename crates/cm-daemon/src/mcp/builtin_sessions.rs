//! `cm` in a person's conversation with Codex or Antigravity: the tools that start sub-sessions,
//! message them and list them, which Claude's conversations have from the app's plugin. What the
//! model gives is checked here and put to the same rules (`crate::chat::sub_sessions`), which
//! answer as soon as they can: only a start the person did not ask for waits, for its card. Whose
//! conversation it is the connection's token says. The card is drawn from the call itself, and
//! finds its answer again in the history: Codex tells which of its calls this is, and with
//! Antigravity the card is known by what it asks for.

mod asked;
mod said;
#[cfg(all(test, feature = "fake", unix))]
mod tests;

use std::sync::{Arc, Weak};

use async_trait::async_trait;
use cm_chat::agy::{AgyCaller, with_outcome};
use cm_chat::codex::{SESSIONS_SERVER, START_OUTCOME, START_SESSION, ToolCaller};
use cm_chat::translate::SubSessionOutcome;
use cm_chat::wire::Decision;
use cm_chat_proto::SubSessionRefusal;
use cm_model::Provider;
use cm_proto::chat::desktop::AppRequestKind;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use self::asked::Choice;
use self::said::{Heard, Reply};
use super::GuestPipe;
use super::builtin_rpc::{self, Progress, Settings, Tools};
use super::codex::OwnRun;
use crate::chat::{ChatService, Live};

/// The name the agents know it by: its tools are `mcp__cm__…`.
pub(super) const NAME: &str = SESSIONS_SERVER;
/// The permission rule that lets its tools through: a start has a card of its own.
pub(super) const ALLOW_RULE: &str = "mcp__cm";

const SEND_TO_SESSION: &str = "send_to_session";
const LIST_SESSIONS: &str = "list_sessions";

const SETTINGS: Settings = Settings {
    name: NAME,
    instructions: "Sub-sessions: separate conversations of this account that the person sees in \
        Claude Manager. Start one to split work off, or to hand it to another agent this account \
        has (Claude, Codex); message them, list them. Each reports back here.",
    // The task and its background may take twenty thousand characters each.
    max_line: 1024 * 1024,
    max_calls: 8,
    busy: "This call did not run: too many others of this conversation still wait. Call again \
           once one of them has its answer.",
};
/// The same where Antigravity is one of the agents.
const SETTINGS_OF_THREE: Settings = Settings {
    instructions: "Sub-sessions: separate conversations of this account that the person sees in \
        Claude Manager. Start one to split work off, or to hand it to another agent it has \
        (Claude, Codex, Antigravity); message them, list them. Each reports back here.",
    ..SETTINGS
};

const UNKNOWN_CALL: &str = "This call did not run: Codex did not say which call of the \
     conversation it is.";
const UNKNOWN_CONVERSATION: &str = "This call did not run: it does not say that it is of this \
     conversation.";
const UNKNOWN_CARD: &str = "This call did not run: Claude Manager could not tell which card of \
     this conversation asks the person about it. Start one sub-session at a time, each with a \
     title of its own.";
const ONLY_MAIN: &str = "Only the main conversation can start or reach sub-sessions.";
const NOT_OPEN: &str = "This conversation is not open in Claude Manager now, so it reaches no \
     sub-sessions.";

/// Serves one connection until it ends or `cancel` fires.
pub(super) async fn serve(
    chats: Weak<ChatService>,
    run: OwnRun,
    pipe: GuestPipe,
    cancel: CancellationToken,
) {
    let mut tools = Sessions {
        chats,
        run,
        choice: None,
    };
    // An agent lists the tools once: they name another added later in the next conversation.
    tools.choice = tools.agents().await;
    let settings = settings_with(tools.choice.as_ref());
    builtin_rpc::serve(settings, Arc::new(tools), pipe, cancel).await;
}

/// An account with others alone reads what it always did.
fn settings_with(choice: Option<&Choice>) -> &'static Settings {
    let is_antigravity = |word: &String| word == Provider::Antigravity.as_str();
    match choice {
        Some(choice) if choice.words.iter().any(is_antigravity) => &SETTINGS_OF_THREE,
        _ => &SETTINGS,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Start,
    Send,
    List,
}

impl Tool {
    fn named(name: &str) -> Option<Self> {
        match name {
            START_SESSION => Some(Self::Start),
            SEND_TO_SESSION => Some(Self::Send),
            LIST_SESSIONS => Some(Self::List),
            _ => None,
        }
    }

    fn kind(self) -> AppRequestKind {
        match self {
            Self::Start => AppRequestKind::StartSession,
            Self::Send => AppRequestKind::SessionMessage,
            Self::List => AppRequestKind::Sessions,
        }
    }
}

/// Who calls, as far as its agent says.
struct Caller {
    agent: Provider,
    /// No subagent of the conversation's.
    is_main: bool,
    /// The item of the card, for an agent that names its calls.
    item: Option<String>,
}

impl Caller {
    /// By what came beside the call (`meta`); why not, in words for the model.
    fn of(live: &Live, meta: &Value) -> Result<Self, &'static str> {
        let own = live.chat().session;
        let agent = live.host.provider;
        match agent {
            Provider::Codex => {
                // Without that its card could never be answered.
                let caller = ToolCaller::of(meta).ok_or(UNKNOWN_CALL)?;
                let is_own = |thread: &String| thread.eq_ignore_ascii_case(&own);
                Ok(Self {
                    agent,
                    is_main: caller.thread.as_ref().is_none_or(is_own),
                    item: Some(caller.item),
                })
            }
            Provider::Antigravity => {
                let caller = AgyCaller::of(meta);
                let is_own = |caller: &AgyCaller| caller.conversation.eq_ignore_ascii_case(&own);
                let caller = caller.filter(is_own).ok_or(UNKNOWN_CONVERSATION)?;
                Ok(Self {
                    agent,
                    is_main: caller.subagent.is_none(),
                    item: None,
                })
            }
            // It has them from the app's plugin.
            Provider::Claude => Err(NOT_OPEN),
        }
    }
}

/// What a call comes to.
struct Answer {
    reply: Reply,
    /// What came of a start, for its card (`SubSessionOutcome::label`).
    label: Option<String>,
    /// Antigravity passes on the words alone: they say it too.
    says_label: bool,
}

impl Answer {
    fn refused(words: &str) -> Self {
        Self::of(Err(words.to_owned()), None, Provider::Codex)
    }

    fn of(reply: Reply, label: Option<String>, agent: Provider) -> Self {
        Self {
            reply,
            label,
            says_label: agent == Provider::Antigravity,
        }
    }

    /// The `result` of the call. The model reads its words alone.
    fn result(self) -> Value {
        let (mut words, is_error) = match self.reply {
            Ok(words) => (words, false),
            Err(words) => (words, true),
        };
        if let Some(label) = self.label.as_ref().filter(|_| self.says_label) {
            words = with_outcome(&words, label);
        }
        let mut result = json!({
            "content": [{ "type": "text", "text": words }],
            "isError": is_error,
        });
        if let Some(label) = self.label.filter(|_| !self.says_label) {
            result["_meta"] = json!({ START_OUTCOME: label });
        }
        result
    }
}

/// The tools of one conversation.
struct Sessions {
    chats: Weak<ChatService>,
    run: OwnRun,
    /// Whom the tools name, as they were listed; none where the account had one agent alone:
    /// then they say nothing of any.
    choice: Option<Choice>,
}

impl Sessions {
    /// The conversation as it is open now; none for one the crew has.
    fn conversation(&self) -> Option<(Arc<ChatService>, Arc<Live>)> {
        if self.run.now().is_some() {
            return None;
        }
        let (service, account) = (self.chats.upgrade()?, self.run.account());
        let mut sessions = self.run.sessions().into_iter();
        let live = sessions.find_map(|session| {
            let live = service.live_session(account, &session)?;
            (live.host.instance == account).then_some(live)
        })?;
        Some((service, live))
    }

    /// Whom its sub-sessions can be with now.
    async fn agents(&self) -> Option<Choice> {
        let (service, live) = self.conversation()?;
        let agents = service.sub_sessions.agents(&live).await?;
        Some(Choice {
            about: agents.about()?,
            words: agents.words(),
        })
    }

    async fn put(&self, tool: Tool, given: &Value, meta: &Value) -> Answer {
        let Some((service, live)) = self.conversation() else {
            return Answer::refused(NOT_OPEN);
        };
        let caller = match Caller::of(&live, meta) {
            Ok(caller) => caller,
            Err(words) => return Answer::refused(words),
        };
        if tool != Tool::List && !caller.is_main {
            return Answer::refused(ONLY_MAIN);
        }
        let input = match tool {
            // By the agents there are now: the account may have another since the tools were
            // listed, and `list_sessions` names that one.
            Tool::Start => asked::start(given, caller.agent, self.agents().await.as_ref()),
            Tool::Send => asked::message(given),
            Tool::List => Ok(json!({})),
        };
        let input = match input {
            Ok(input) => input,
            Err(words) => {
                let label = (tool == Tool::Start).then(invalid).flatten();
                return Answer::of(Err(words), label, caller.agent);
            }
        };
        let item = match (caller.item, tool) {
            (Some(item), _) => item,
            // A yes to another's card would open what nobody said yes to.
            (None, Tool::Start) => match live.calls.starts.take(given).await {
                Some(item) => item,
                None => return Answer::refused(UNKNOWN_CARD),
            },
            // These have no card.
            (None, Tool::Send | Tool::List) => uuid::Uuid::new_v4().to_string(),
        };
        let title = asked::text(&input, "title").unwrap_or_default().to_owned();
        let rules = &service.sub_sessions;
        let answered = rules.call(&live, &item, tool.kind(), Some(input));
        let Some(answered) = answered.await else {
            return Answer::refused(NOT_OPEN);
        };
        let heard = Heard {
            is_allowed: answered.decision == Decision::Allow,
            answers: &answered.answers,
            message: answered.message.as_deref(),
        };
        let reply = match tool {
            Tool::Start => said::start(&heard, &title),
            Tool::Send => said::message(&heard),
            Tool::List => said::list(&heard),
        };
        Answer::of(reply, answered.label, caller.agent)
    }
}

/// Of a start that was not even put to the rules, for its card.
fn invalid() -> Option<String> {
    let outcome = SubSessionOutcome {
        is_started: false,
        session: None,
        refusal: Some(SubSessionRefusal::Invalid),
        limit: None,
        resets_at: None,
    };
    outcome.label()
}

#[async_trait]
impl Tools for Sessions {
    fn definitions(&self) -> Value {
        asked::definitions(self.choice.as_ref())
    }

    async fn call(&self, name: String, arguments: Value, progress: Progress) -> Value {
        self.call_with(name, arguments, Value::Null, progress).await
    }

    async fn call_with(
        &self,
        name: String,
        arguments: Value,
        meta: Value,
        _progress: Progress,
    ) -> Value {
        let answer = match Tool::named(&name) {
            Some(tool) => self.put(tool, &arguments, &meta).await,
            None => Answer::refused("there is no such tool"),
        };
        answer.result()
    }
}
