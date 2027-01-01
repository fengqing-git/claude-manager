//! The conversations with Codex and with Antigravity this daemon opened, by the tokens their MCP
//! programs show.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_chat::agy::AgyCaller;
use cm_model::InstanceId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::chat::runners::OwnServer;
use crate::mcp::protocol::HubCaller;

/// What the MCP programs of one conversation with Codex show, to say whose they are. It is kept
/// with the conversation and given to those programs alone: never logged, and never in what
/// Codex's server keeps of the conversation.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct ConversationToken(String);

impl ConversationToken {
    fn new() -> Self {
        Self(Uuid::new_v4().hyphenated().to_string())
    }

    /// One read from a file or heard from Linux; none for anything not made here.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let is_sound = cm_conversations::is_uuid(text);
        is_sound.then(|| Self(text.to_ascii_lowercase()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ConversationToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConversationToken(…)")
    }
}

#[derive(Debug)]
struct Known {
    account: InstanceId,
    /// What it went by, oldest first: the daemon's stand-in, then Codex's own id.
    sessions: Vec<String>,
    own: Option<OwnServer>,
    /// It has none of this computer's servers for as long as Codex's keeps it open.
    lacks_tools: bool,
    /// It is one with Antigravity.
    is_with_agy: bool,
}

impl Known {
    fn is(&self, account: InstanceId, session: &str) -> bool {
        self.account == account && self.sessions.iter().any(|known| known == session)
    }
}

/// Whose MCP programs show which token. Nothing is let go: Codex's server may have a conversation
/// open long after its last viewer left.
#[derive(Debug, Default)]
pub(crate) struct Conversations(Mutex<HashMap<ConversationToken, Known>>);

impl Conversations {
    /// The token of `account`'s conversation `session`: the one it has, else `kept` from before
    /// the daemon started, else a new one.
    pub(crate) fn token(
        &self,
        account: InstanceId,
        session: &str,
        kept: Option<&ConversationToken>,
    ) -> ConversationToken {
        let session = session.to_ascii_lowercase();
        let mut known = self.lock();
        if let Some(token) = of(&known, account, &session) {
            return token;
        }
        let token = kept
            .and_then(|kept| ConversationToken::parse(kept.as_str()))
            .filter(|kept| !known.contains_key(kept))
            .unwrap_or_else(ConversationToken::new);
        let conversation = Known {
            account,
            sessions: vec![session],
            own: None,
            lacks_tools: false,
            is_with_agy: false,
        };
        known.insert(token.clone(), conversation);
        token
    }

    /// A program of agy's is about to start for `account`'s conversation `session`, by agy's id
    /// for it or the daemon's stand-in. `host` is the id of the chat host it runs in, with which
    /// the program is started, as it says itself: `agy-mcp` shows it in the form of a token.
    /// `own`: as [`Self::runs_for`]. An earlier program of the conversation's has no say after
    /// it. False where `host` is no such id.
    pub(crate) fn begins(
        &self,
        account: InstanceId,
        host: &str,
        session: &str,
        own: Option<&OwnServer>,
    ) -> bool {
        let Some(token) = Uuid::try_parse(host).ok().and_then(|host| {
            let host = host.hyphenated().to_string();
            ConversationToken::parse(&host)
        }) else {
            return false;
        };
        let session = session.to_ascii_lowercase();
        let mut known = self.lock();
        known
            .retain(|other, one| *other == token || !one.is_with_agy || !one.is(account, &session));
        let conversation = known.entry(token).or_insert_with(|| Known {
            account,
            sessions: Vec::new(),
            own: None,
            lacks_tools: false,
            is_with_agy: true,
        });
        // Another account's or one of Codex's is never taken over.
        if conversation.account != account || !conversation.is_with_agy {
            return false;
        }
        if !conversation.sessions.contains(&session) {
            conversation.sessions.push(session);
        }
        conversation.own = own.cloned();
        true
    }

    pub(super) fn is_with_agy(&self, account: InstanceId, token: &ConversationToken) -> bool {
        let known = self.lock();
        let conversation = known.get(token).filter(|known| known.account == account);
        conversation.is_some_and(|known| known.is_with_agy)
    }

    /// Whether a call that comes with `meta` beside its arguments is `token`'s conversation's.
    /// With Codex the token alone says so. agy says it with each call: a subagent's is another
    /// conversation, which names the one it works for.
    pub(super) fn makes(
        &self,
        account: InstanceId,
        token: &ConversationToken,
        meta: &Value,
    ) -> bool {
        let known = self.lock();
        let Some(known) = known.get(token).filter(|known| known.account == account) else {
            return false;
        };
        if !known.is_with_agy {
            return true;
        }
        AgyCaller::of(meta).is_some_and(|caller| known.is(account, &caller.conversation))
    }

    /// Its agent named the conversation that went by `stand_in`.
    pub(crate) fn named(&self, account: InstanceId, stand_in: &str, session: &str) {
        let (stand_in, session) = (stand_in.to_ascii_lowercase(), session.to_ascii_lowercase());
        let mut known = self.lock();
        if of(&known, account, &session).is_some() {
            return;
        }
        let named = known.values_mut().find(|one| one.is(account, &stand_in));
        if let Some(named) = named {
            named.sessions.push(session);
        }
    }

    /// The run the daemon opens the conversation for now; none once a person has it.
    pub(crate) fn runs_for(&self, token: &ConversationToken, own: Option<&OwnServer>) {
        if let Some(known) = self.lock().get_mut(token) {
            known.own = own.cloned();
        }
    }

    pub(crate) fn opened(&self, token: &ConversationToken, lacks_tools: bool) {
        if let Some(known) = self.lock().get_mut(token) {
            known.lacks_tools = lacks_tools;
        }
    }

    pub(super) fn lacks_tools(&self, token: &ConversationToken) -> bool {
        self.lock()
            .get(token)
            .is_some_and(|known| known.lacks_tools)
    }

    /// The run `token`'s conversation is in now.
    pub(crate) fn own(&self, account: InstanceId, token: &ConversationToken) -> Option<OwnServer> {
        let known = self.lock();
        let conversation = known.get(token).filter(|known| known.account == account);
        conversation?.own.clone()
    }

    /// One name for all that the conversation behind `token` asks for, which stays when Codex's
    /// server names it; none for a token `account` has no conversation of.
    pub(crate) fn name(&self, account: InstanceId, token: &ConversationToken) -> Option<String> {
        let known = self.lock();
        let conversation = known.get(token).filter(|known| known.account == account);
        conversation?.sessions.first().cloned()
    }

    /// Every name the conversation behind `token` went by, oldest first; none for a token
    /// `account` has no conversation of.
    pub(crate) fn sessions(&self, account: InstanceId, token: &ConversationToken) -> Vec<String> {
        let known = self.lock();
        let conversation = known.get(token).filter(|known| known.account == account);
        conversation.map_or_else(Vec::new, |known| known.sessions.clone())
    }

    /// Takes from `caller` the token it shows. From here on the caller goes by the name of its
    /// conversation, as one of Claude Code's does; by its process, like any other, where
    /// `account` has no conversation of that token.
    pub(in crate::mcp) fn recognize(
        &self,
        account: InstanceId,
        caller: &mut HubCaller,
    ) -> Option<ConversationToken> {
        let token = caller.conversation.take()?;
        caller.session = Some(self.name(account, &token)?);
        Some(token)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<ConversationToken, Known>> {
        // Every change leaves the map whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn of(
    known: &HashMap<ConversationToken, Known>,
    account: InstanceId,
    session: &str,
) -> Option<ConversationToken> {
    let found = known.iter().find(|(_, known)| known.is(account, session));
    found.map(|(token, _)| token.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAND_IN: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    const NAMED: &str = "1f4e2c1a-7b3d-7e5f-8a9b-1c2d3e4f5a6b";
    const OTHER: &str = "2f4e2c1a-7b3d-7e5f-8a9b-1c2d3e4f5a6b";

    #[test]
    fn a_conversation_keeps_its_token_under_every_name_it_goes_by() {
        let (known, account) = (Conversations::default(), InstanceId::generate());
        let token = known.token(account, STAND_IN, None);
        assert_eq!(known.token(account, &STAND_IN.to_uppercase(), None), token);
        known.named(account, STAND_IN, NAMED);
        assert_eq!(known.token(account, NAMED, None), token);
        assert_eq!(known.token(account, STAND_IN, None), token);
        assert_eq!(known.name(account, &token).as_deref(), Some(STAND_IN));
        assert_eq!(known.sessions(account, &token), [STAND_IN, NAMED]);
        assert_ne!(known.token(account, OTHER, None), token);
    }

    #[test]
    fn one_kept_from_before_is_taken_up_and_anything_else_is_not() {
        let (known, account) = (Conversations::default(), InstanceId::generate());
        let kept = ConversationToken::new();
        assert_eq!(known.token(account, NAMED, Some(&kept)), kept);
        // Another conversation never gets it, whatever its file says.
        assert_ne!(known.token(account, OTHER, Some(&kept)), kept);
        for broken in ["", "builtin:task/1/2", "../../etc/passwd"] {
            let broken = ConversationToken(broken.to_owned());
            let session = Uuid::new_v4().to_string();
            assert_ne!(known.token(account, &session, Some(&broken)), broken);
        }
    }

    #[test]
    fn a_token_says_nothing_in_another_account() {
        let known = Conversations::default();
        let (account, stranger) = (InstanceId::generate(), InstanceId::generate());
        let token = known.token(account, NAMED, None);
        let run = OwnServer::Member("builtin:task/1/2".to_owned());
        known.runs_for(&token, Some(&run));
        assert_eq!(known.name(stranger, &token), None);
        assert!(known.sessions(stranger, &token).is_empty());
        assert_eq!(known.own(stranger, &token), None);
        assert_ne!(known.token(stranger, NAMED, None), token);
        assert_eq!(known.own(account, &token), Some(run));
    }

    #[test]
    fn the_run_it_is_in_is_the_one_it_was_opened_for_last() {
        let (known, account) = (Conversations::default(), InstanceId::generate());
        let token = known.token(account, NAMED, None);
        assert_eq!(known.own(account, &token), None);
        for run in ["builtin:task/1/2", "builtin:task/1/3"] {
            let run = OwnServer::Member(run.to_owned());
            known.runs_for(&token, Some(&run));
            assert_eq!(known.own(account, &token), Some(run));
        }
        known.runs_for(&token, None);
        assert_eq!(known.own(account, &token), None);
    }

    /// All of an account's conversations with Codex ask from one process.
    #[test]
    fn a_caller_goes_by_its_conversation_and_its_token_goes_no_further() {
        let (known, account) = (Conversations::default(), InstanceId::generate());
        let shown = |token: &ConversationToken| HubCaller {
            pid: 4242,
            session: None,
            conversation: Some(token.clone()),
        };
        let mut names = Vec::new();
        for session in [STAND_IN, OTHER] {
            let token = known.token(account, session, None);
            let mut caller = shown(&token);
            assert_eq!(known.recognize(account, &mut caller), Some(token));
            assert_eq!(caller.conversation, None);
            names.extend(caller.session);
        }
        assert_eq!(names, [STAND_IN, OTHER]);

        let stranger = InstanceId::generate();
        let token = known.token(account, STAND_IN, None);
        for (account, token) in [(stranger, token), (account, ConversationToken::new())] {
            let mut caller = shown(&token);
            assert_eq!(known.recognize(account, &mut caller), None);
            let expected = HubCaller {
                pid: 4242,
                session: None,
                conversation: None,
            };
            assert_eq!(caller, expected);
        }
    }

    /// The id of a chat host, and how `agy-mcp` shows it.
    const HOST: &str = "aa4e2c1a7b3d4e5f8a9b1c2d3e4f5a6b";
    const SHOWN: &str = "aa4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    fn meta(conversation: &str, root: &str) -> Value {
        serde_json::json!({
            "antigravity.google/conversation_id": conversation,
            "antigravity.google/root_conversation_id": root,
            "progressToken": "any:1",
        })
    }

    #[test]
    fn agy_says_with_each_call_whose_it_is() {
        let (known, account) = (Conversations::default(), InstanceId::generate());
        let shown = ConversationToken::parse(SHOWN).unwrap();
        let run = OwnServer::Member("builtin:task/1/2".to_owned());
        assert!(known.begins(account, HOST, STAND_IN, Some(&run)));
        assert_eq!(known.own(account, &shown), Some(run));
        assert!(!known.makes(account, &shown, &meta(NAMED, NAMED)));
        known.named(account, STAND_IN, NAMED);
        assert!(known.makes(account, &shown, &meta(NAMED, NAMED)));
        assert!(known.makes(account, &shown, &meta(OTHER, NAMED)));
        for strange in [
            meta(OTHER, OTHER),
            meta(NAMED, OTHER),
            meta("", ""),
            serde_json::json!({ "progressToken": "any:1" }),
            Value::Null,
        ] {
            assert!(!known.makes(account, &shown, &strange), "{strange}");
        }
        let stranger = InstanceId::generate();
        assert!(!known.makes(stranger, &shown, &meta(NAMED, NAMED)));
        assert!(!known.begins(stranger, HOST, NAMED, None));
        assert!(!known.begins(account, "no host", NAMED, None));

        // Codex says something else beside its calls, which nobody here asks about.
        let token = known.token(account, OTHER, None);
        assert!(known.makes(account, &token, &Value::Null));
    }

    #[test]
    fn a_program_that_another_one_followed_has_no_say() {
        let (known, account) = (Conversations::default(), InstanceId::generate());
        let shown = ConversationToken::parse(SHOWN).unwrap();
        let run = OwnServer::Lead("builtin:crew/1/2".to_owned());
        assert!(known.begins(account, HOST, NAMED, Some(&run)));
        let next = "bb4e2c1a7b3d4e5f8a9b1c2d3e4f5a6b";
        assert!(known.begins(account, next, NAMED, None));
        assert_eq!(known.name(account, &shown), None);
        assert!(!known.makes(account, &shown, &meta(NAMED, NAMED)));
        // The same host starts another program, now without a run.
        assert!(known.begins(account, HOST, NAMED, Some(&run)));
        assert!(known.begins(account, HOST, NAMED, None));
        assert_eq!(known.own(account, &shown), None);
        assert_eq!(known.sessions(account, &shown), [NAMED]);
    }

    #[test]
    fn a_token_is_never_written_out_for_people() {
        let (known, account) = (Conversations::default(), InstanceId::generate());
        let token = known.token(account, NAMED, None);
        assert!(!format!("{token:?} {known:?}").contains(token.as_str()));
    }
}
