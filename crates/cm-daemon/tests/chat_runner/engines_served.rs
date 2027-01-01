//! Whose sign-in a conversation works with (`docs/engines.md`): its own choice or the account's
//! setting, refused with a code the app knows when a person must sign in first, switched in the
//! same session once the turn is over, however it ended, and kept wherever the conversation is
//! taken up again.

use cm_client::ChatWatchItem;
use cm_daemon::testing::sign_ins;
use cm_instance::{CliLogin, PlaceSignIn, SignInKind, SignIns};
use cm_model::ClaudeEngineSetting;
use cm_proto::chat::desktop::DesktopEngine;
use cm_proto::chat::{ChatCommandResult, ChatOpened, ClaudeEngine};
use cm_proto::{
    ApiError, ChatHostRoleState, ClaudeEngineStanding, ErrorCode, InstancePatch, UpdateInstance,
    ViewerPlace, method,
};
use serde_json::{Value, json};

use crate::served::{Served, has, next, until};
use crate::support::{WAIT, commands_until, event, file_until};

fn place(email: &str) -> PlaceSignIn {
    PlaceSignIn {
        login: CliLogin::Stored,
        kind: None,
        key: None,
        email: Some(email.to_owned()),
        has_ended: false,
        organization: None,
    }
}

/// Claude Code's own sign-in, and Claude Desktop's account, authorized or not.
pub fn both(is_authorized: bool) -> SignIns {
    SignIns {
        cli: place("cli@example.com"),
        second: is_authorized.then(|| place("desk@example.com")),
        desktop: Some("desk@example.com".into()),
        ..SignIns::default()
    }
}

impl Served {
    async fn instance(&self) -> cm_model::InstanceId {
        self.run.hosts().await[0].instance
    }

    pub async fn signed_in(&self, found: SignIns) {
        let host = self.run.host().await;
        sign_ins(self.run.daemon.paths.data_dir(), host.instance, found).unwrap();
    }

    pub async fn refused(&self, host: &str) -> ApiError {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let hosts = self.run.hosts().await;
            let found = hosts.iter().find(|listed| listed.id == host).unwrap();
            if let Some(ChatHostRoleState::Failed { error }) =
                found.terminal.as_ref().map(|role| role.state.clone())
            {
                return error;
            }
            assert!(tokio::time::Instant::now() < deadline, "{found:#?}");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    async fn engine_until(
        &self,
        chat: &Value,
        enough: impl Fn(&Option<DesktopEngine>) -> bool,
    ) -> DesktopEngine {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let desktop = self
                .app
                .call::<method::ChatDesktopGet>(serde_json::from_value(chat.clone()).unwrap())
                .await
                .unwrap();
            if enough(&desktop.engine) {
                return desktop.engine.unwrap();
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "{:?}",
                desktop.engine
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    async fn set_engine(
        &self,
        chat: &Value,
        key: &str,
        engine: Option<ClaudeEngine>,
    ) -> Result<(), ApiError> {
        let mut action = json!({"kind": "setEngine"});
        if let Some(engine) = engine {
            action["engine"] = engine.as_str().into();
        }
        let command = json!({"chat": chat["chat"], "key": key, "action": action});
        self.app
            .call::<method::ChatDesktopCommandSend>(serde_json::from_value(command).unwrap())
            .await
    }

    /// The `run`th Claude Code's `CLAUDE_CONFIG_DIR`.
    async fn place_of(&self, run: u32) -> String {
        file_until(&self.run.ctl_file(&format!("claude-{run}.args")), |bytes| {
            !bytes.is_empty()
        })
        .await;
        std::fs::read_to_string(self.run.ctl_file(&format!("claude-{run}.place"))).unwrap()
    }
}

const SECOND: &str = "/home/user/.claude-desktop";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_waits_for_the_person_and_starts_once_authorized() {
    let served = Served::start().await;
    served.signed_in(both(false)).await;
    let (host, started) = served.start_chat(json!({"engine": "desktop"})).await;
    let error = served.refused(&host).await;
    assert_eq!(error.code, ErrorCode::EngineNotAuthorized);
    assert_eq!(error.param("engine"), Some("desktop"));
    assert_eq!(error.param("email"), Some("desk@example.com"));
    assert_eq!(error.param("account"), Some("claude1"));
    let chat = json!({"chat": started.chat});
    let ended = served
        .app
        .call::<method::ChatDesktopGet>(serde_json::from_value(chat.clone()).unwrap())
        .await
        .unwrap();
    assert_eq!(ended.engine, None, "nothing ran");
    // Not tried over and over: only a person mends it.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!served.run.ctl_file("claude-1.args").exists());
    let hosts = served.run.hosts().await;
    let host = hosts.iter().find(|listed| listed.id == host).unwrap();
    assert_eq!(host.recovery, None);

    served.signed_in(both(true)).await;
    let (_, again) = served
        .start_chat(json!({
            "resume": {"session": started.chat.session, "isFork": false},
            "engine": "desktop",
        }))
        .await;
    assert_eq!(served.place_of(1).await, SECOND);
    let engine = served
        .engine_until(&json!({"chat": again.chat}), Option::is_some)
        .await;
    assert_eq!(
        engine,
        DesktopEngine {
            choice: Some(ClaudeEngine::Desktop),
            engine: ClaudeEngine::Desktop,
            is_switching: false,
        }
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_account_says_what_a_conversation_without_a_choice_works_with() {
    let served = Served::start().await;
    served.signed_in(both(true)).await;
    let (_, _) = served.start_chat(json!({})).await;
    assert_eq!(served.place_of(1).await, "", "both: Claude Code's own");
    let instance = served.instance().await;
    let set = served
        .app
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: instance,
            patch: InstancePatch {
                engine: Some(ClaudeEngineSetting::Desktop),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(set.instance.engine, ClaudeEngineSetting::Desktop);
    let engines = set.status.engines.unwrap();
    assert_eq!(engines.desktop.state, ClaudeEngineStanding::Ready);
    assert_eq!(engines.auto, Some(ClaudeEngine::Cli));
    served.start_chat(json!({})).await;
    assert_eq!(served.place_of(2).await, SECOND);
    served.start_chat(json!({"engine": "cli"})).await;
    assert_eq!(served.place_of(3).await, "", "its own choice first");

    // Nobody is signed in to Claude Code any more: only Claude Desktop's account is there.
    served
        .app
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: instance,
            patch: InstancePatch {
                engine: Some(ClaudeEngineSetting::Auto),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let alone = SignIns {
        cli: PlaceSignIn::default(),
        ..both(true)
    };
    served.signed_in(alone).await;
    served.start_chat(json!({})).await;
    assert_eq!(served.place_of(4).await, SECOND);
    let (host, _) = served.start_chat(json!({"engine": "cli"})).await;
    let error = served.refused(&host).await;
    assert_eq!(error.code, ErrorCode::EngineSignedOut);
    assert_eq!(error.param("engine"), Some("cli"));
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_goes_on_in_the_same_session_and_one_that_cannot_start_goes_back() {
    let served = Served::start().await;
    served.signed_in(both(true)).await;
    let (host, started) = served.start_chat(json!({})).await;
    let chat = json!({"chat": started.chat});
    served.hello(&host, 1, &started.chat.session).await;
    served
        .engine_until(&chat, |engine| {
            engine.is_some_and(|engine| engine.engine == ClaudeEngine::Cli)
        })
        .await;
    served
        .set_engine(&chat, "e1", Some(ClaudeEngine::Desktop))
        .await
        .unwrap();
    assert_eq!(served.place_of(2).await, SECOND);
    let shown = served
        .engine_until(&chat, |engine| {
            engine.is_some_and(|engine| engine.engine == ClaudeEngine::Desktop)
        })
        .await;
    assert!(shown.is_switching, "until its plugin says hello");
    served.hello(&host, 2, &started.chat.session).await;
    served
        .engine_until(&chat, |engine| {
            engine.is_some_and(|engine| !engine.is_switching)
        })
        .await;

    // Checked before anything changes.
    served.signed_in(both(false)).await;
    let error = served
        .set_engine(&chat, "e2", Some(ClaudeEngine::Desktop))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::EngineNotAuthorized);
    served.signed_in(both(true)).await;
    served.set_engine(&chat, "e3", None).await.unwrap();
    assert_eq!(served.place_of(3).await, "", "the account's again");
    served.hello(&host, 3, &started.chat.session).await;
    let settled = served
        .engine_until(&chat, |engine| {
            engine.is_some_and(|engine| !engine.is_switching)
        })
        .await;
    assert_eq!(settled.choice, None);
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_is_not_refused_for_an_answer_that_never_came() {
    let served = Served::start().await;
    let alone = SignIns {
        cli: PlaceSignIn::default(),
        ..both(true)
    };
    served.signed_in(alone.clone()).await;
    let (host, started) = served.start_chat(json!({"engine": "desktop"})).await;
    let chat = json!({"chat": started.chat});
    served.hello(&host, 1, &started.chat.session).await;
    let error = served
        .set_engine(&chat, "e1", Some(ClaudeEngine::Cli))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::EngineSignedOut);

    // Something was set for it since, and it was too busy to say whether it works with that.
    let unsaid = SignIns {
        cli: PlaceSignIn {
            login: CliLogin::Configured,
            kind: Some(SignInKind::Unsure),
            ..PlaceSignIn::default()
        },
        is_unanswered: true,
        ..alone
    };
    served.signed_in(unsaid).await;
    served
        .set_engine(&chat, "e2", Some(ClaudeEngine::Cli))
        .await
        .unwrap();
    assert_eq!(served.place_of(2).await, "");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_used_up_limit_leaves_the_way_to_another_sign_in_which_sends_nothing_by_itself() {
    let served = Served::start().await;
    served.signed_in(both(true)).await;
    let (host, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    let chat = json!({"chat": started.chat});
    served.hello(&host, 1, &session).await;
    let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    let is_now = |state: &'static str| {
        move |item: &ChatWatchItem| {
            has(item, |event| {
                event["kind"] == "statusChanged" && event["status"]["state"] == state
            })
        }
    };
    let turn_start = json!({"kind": "turn_start", "turn": "t1", "session": session});
    served.run.say(&host, &[event(turn_start)]);
    until(&mut tab, is_now("replying")).await;
    let send = json!({"kind": "send", "text": "later"});
    let queued = served.command(&started.chat, "k1", send, None).await;
    assert_eq!(queued.unwrap(), ChatCommandResult::Queued { position: 1 });
    let used_up =
        json!([{"kind": "five_hour", "percentUsed": 100, "resetsAt": "2099-01-01T03:00:00Z"}]);
    let words = "You've hit your 5-hour limit \u{b7} resets 11am (Asia/Taipei)";
    served.run.say(
        &host,
        &[
            event(json!({"kind": "usage", "rateLimits": used_up})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "error", "detail": words})),
        ],
    );
    until(&mut tab, is_now("failed")).await;

    served
        .set_engine(&chat, "e1", Some(ClaudeEngine::Desktop))
        .await
        .unwrap();
    assert_eq!(served.place_of(2).await, SECOND);
    served.hello(&host, 2, &session).await;
    let is_settled = |engine: &Option<DesktopEngine>| {
        engine
            .as_ref()
            .is_some_and(|engine| engine.engine == ClaudeEngine::Desktop && !engine.is_switching)
    };
    served.engine_until(&chat, is_settled).await;
    let mut again = served.watch(&started.chat, "again", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut again).await else {
        panic!("a snapshot");
    };
    let waiting: Vec<bool> = snapshot.queue.iter().map(|sent| sent.is_failed).collect();
    assert_eq!(waiting, [true], "it waits for the person");

    let retry = json!({"kind": "retry"});
    served
        .command(&started.chat, "r1", retry, None)
        .await
        .unwrap();
    let is_fill = |command: &Value| command["type"] == "fill_prompt" && command["over"].is_null();
    let commands = commands_until(&served.run.bridge(&host), is_fill).await;
    let fills: Vec<_> = commands.iter().filter(|command| is_fill(command)).collect();
    assert_eq!(fills.len(), 1);
    assert_eq!(fills[0]["text"], "later ");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_keeps_its_engine_after_a_restart_in_a_fork_and_a_sub_session() {
    let served = Served::start().await;
    served.signed_in(both(true)).await;
    let (host, started) = served.start_chat(json!({"engine": "desktop"})).await;
    let session = started.chat.session.clone();
    assert_eq!(served.place_of(1).await, SECOND);
    served.hello(&host, 1, &session).await;
    let (_, _) = served.start_chat(json!({"parent": session.clone()})).await;
    assert_eq!(served.place_of(2).await, SECOND, "a sub-session");

    let served = served.restart().await;
    served.signed_in(both(true)).await;
    served
        .start_chat(json!({"resume": {"session": session.clone(), "isFork": true}}))
        .await;
    assert_eq!(served.place_of(3).await, SECOND, "a fork");
    served
        .start_chat(json!({"resume": {"session": session, "isFork": false}}))
        .await;
    assert_eq!(served.place_of(4).await, SECOND, "taken up again");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_never_moves_to_another_sign_in_by_itself() {
    let served = Served::start().await;
    served.signed_in(both(true)).await;
    let (host, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    assert_eq!(served.place_of(1).await, "");
    served.hello(&host, 1, &session).await;
    let chat = json!({"chat": started.chat});
    served.engine_until(&chat, Option::is_some).await;

    let served = served.restart().await;
    // Nobody is signed in to Claude Code any more: 自動 is now Claude Desktop's account.
    let alone = SignIns {
        cli: PlaceSignIn::default(),
        ..both(true)
    };
    served.signed_in(alone.clone()).await;
    let resumed = json!({"resume": {"session": session.clone(), "isFork": false}});
    let (host, _) = served.start_chat(resumed.clone()).await;
    let error = served.refused(&host).await;
    assert_eq!(error.code, ErrorCode::EngineSignedOut);
    assert_eq!(error.param("engine"), Some("cli"));

    // The account's default changes: it goes on as it was.
    served.signed_in(both(true)).await;
    let instance = served.instance().await;
    served
        .app
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: instance,
            patch: InstancePatch {
                engine: Some(ClaudeEngineSetting::Desktop),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let (host, again) = served.start_chat(resumed.clone()).await;
    assert_eq!(served.place_of(2).await, "", "Claude Code's own, as before");
    served.hello(&host, 2, &again.chat.session).await;

    // The same account in the other place is no other sign-in.
    let served = served.restart().await;
    let same = SignIns {
        cli: PlaceSignIn {
            has_ended: true,
            ..place("desk@example.com")
        },
        ..both(true)
    };
    served.signed_in(same).await;
    served.start_chat(resumed.clone()).await;
    assert_eq!(served.place_of(3).await, SECOND);

    // Only the person moves it.
    let served = served.restart().await;
    served.signed_in(alone).await;
    let mut chosen = resumed;
    chosen["engine"] = "desktop".into();
    served.start_chat(chosen).await;
    assert_eq!(served.place_of(4).await, SECOND);
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sub_session_claude_starts_works_with_its_parents_sign_in() {
    let served = Served::start().await;
    served.signed_in(both(true)).await;
    let (host, started) = served.start_chat(json!({"engine": "desktop"})).await;
    let session = started.chat.session.clone();
    assert_eq!(served.place_of(1).await, SECOND);
    let mut tab = served
        .watch(&started.chat, "main", cm_proto::ViewerPlace::Tab)
        .await;
    crate::served::next(&mut tab).await;
    served.hello(&host, 1, &session).await;
    served.run.say(
        &host,
        &[json!({"type": "permission", "id": "s-1", "kind": "session",
            "tool": "mcp__cm__start_session", "input": {"title": "Fix CI",
            "prompt": "Make CI green", "context": "", "worktree": false, "folder": null,
            "isAsked": false}})],
    );
    crate::served::until(&mut tab, |item| {
        crate::served::has(item, |body| {
            body["item"]["id"] == "request-s-1"
                && body["item"]["body"]["state"]["state"] == "pending"
        })
    })
    .await;
    let action = json!({"kind": "answer", "card": "request-s-1",
        "answer": {"kind": "subSession", "isStarted": true}});
    served
        .command(&started.chat, "k1", action, None)
        .await
        .unwrap();
    assert_eq!(served.place_of(2).await, SECOND, "the parent's sign-in");
    served.stop().await;
}
