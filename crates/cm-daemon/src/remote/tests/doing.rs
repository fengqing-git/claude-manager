//! What a phone of the second contract version does in a conversation (`remote.md`, 第二期契約,
//! P2), over a real session against the scripted chat service: what `computer.get` gives it,
//! each action's switches before the service is reached and again as the work runs, slash
//! commands, the effort, the settings beside the model, background tasks, files to mention and
//! ending a conversation the computer runs for phones.

use cm_chat_proto::desktop::DesktopAction;
use cm_chat_proto::{Capability, PermissionModeId};
use cm_proto::{ErrorCode, RemoteAction, RemoteOutcome};
use cm_remote::api::{ApiError, Missing, OpenPlace, PhoneCapability};
use serde_json::{Value, json};

use super::api::{Api, chat_json, command, connected, forbidden};
use crate::remote::testing::chats::{chat, live};
use crate::remote::testing::desktop::desktop;

/// What a phone of the second contract version asks for beyond version 1.
const DO: [&str; 6] = [
    "slashCommands",
    "skipQuestions",
    "retry",
    "unqueueDrop",
    "effort",
    "worktreeStart",
];

const METHODS: [&str; 8] = [
    "chat.setting",
    "chat.stopTask",
    "chat.files",
    "chat.branch",
    "chat.end",
    "worktree.list",
    "worktree.status",
    "worktree.remove",
];

/// A phone given everything the second contract version lets it do in a conversation.
pub(super) async fn doing_more() -> Api {
    let mut api = connected().await;
    let mut asked = Capability::V1.to_vec();
    asked.extend(Capability::PHONE);
    let info = api
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1, "capabilities": asked}}),
        )
        .await
        .unwrap();
    let given = info["chat"]["capabilities"].as_array().unwrap();
    for capability in DO {
        assert!(given.contains(&json!(capability)), "{capability}: {info}");
    }
    for method in METHODS {
        assert!(
            info["methods"].as_array().unwrap().contains(&json!(method)),
            "{method}"
        );
    }
    api
}

fn setting(key: &str, action: Value) -> Value {
    json!({"chat": chat_json(), "key": key, "action": action})
}

/// How each of the phone's `action`s came out, oldest first.
pub(super) async fn recorded(api: &Api, action: RemoteAction) -> Vec<RemoteOutcome> {
    let mut outcomes: Vec<RemoteOutcome> = api
        .activity()
        .await
        .into_iter()
        .filter(|entry| entry.action == action)
        .map(|entry| entry.outcome)
        .collect();
    outcomes.reverse();
    outcomes
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_did_not_ask_is_given_none_of_it() {
    let mut api = connected().await;
    let info = api
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1, "capabilities": Capability::V1}}),
        )
        .await
        .unwrap();
    let given = info["chat"]["capabilities"].as_array().unwrap();
    for capability in DO {
        assert!(!given.contains(&json!(capability)), "{capability}");
    }
    api.switches(true, true).await;
    api.chats.set(chat(), live(PermissionModeId::Default));
    let slash = command("s1", json!({"kind": "send", "text": "/compact"}));
    assert!(matches!(
        api.call("chat.command", slash).await,
        Err(ApiError::Unsupported { .. })
    ));
    assert!(api.chats.commands().is_empty());
}

#[tokio::test(start_paused = true)]
async fn each_action_needs_its_switches_before_the_service_is_reached() {
    let mut api = doing_more().await;
    api.chats.set(chat(), live(PermissionModeId::Default));
    api.chats.show_desktop(Some(desktop()));
    let full_access = [
        (
            "chat.setting",
            setting("k1", json!({"kind": "fast", "isOn": true})),
        ),
        (
            "chat.branch",
            json!({"chat": chat_json(), "key": "b1", "kind": "duplicate"}),
        ),
        (
            "worktree.remove",
            json!({"account": chat().instance, "worktree": "w1", "key": "r1", "confirm": true}),
        ),
        (
            "chat.command",
            command("s1", json!({"kind": "send", "text": "/compact"})),
        ),
        (
            "chat.command",
            command("e1", json!({"kind": "setEffort", "level": "high"})),
        ),
    ];
    for (method, body) in full_access.clone() {
        assert_eq!(
            api.call(method, body).await,
            forbidden(PhoneCapability::FullAccess),
            "{method}"
        );
    }
    let calls = api.chats.calls();
    for reached in ["control", "branch", "ask", "command"] {
        assert!(!calls.contains(&reached), "{reached}: {calls:?}");
    }
    assert_eq!(
        recorded(&api, RemoteAction::Setting).await,
        [RemoteOutcome::Refused]
    );
    // What needs the switch to send goes without full access.
    api.call(
        "chat.stopTask",
        json!({"chat": chat_json(), "task": "b", "key": "t1"}),
    )
    .await
    .unwrap();
    api.call("chat.files", json!({"chat": chat_json(), "query": "src"}))
        .await
        .unwrap();
    api.call("chat.end", json!({"chat": chat_json(), "key": "x1"}))
        .await
        .unwrap();
    // Turned on, the same requests reach it.
    api.switches(true, true).await;
    api.call("chat.setting", full_access[0].1.clone())
        .await
        .unwrap();
    assert_eq!(
        api.chats.doing.controls(),
        [
            (
                "t1".to_owned(),
                DesktopAction::StopTask {
                    task: "b".to_owned()
                }
            ),
            ("k1".to_owned(), DesktopAction::SetFast { is_on: true })
        ]
    );
}

/// The switches are read again when the work runs: a setting queued behind another while the
/// person turns full access off goes no further.
#[tokio::test(start_paused = true)]
async fn the_switches_are_read_again_as_the_work_runs() {
    let mut api = doing_more().await;
    api.switches(true, true).await;
    api.chats.show_desktop(Some(desktop()));
    let held = api.chats.doing.hold("control");
    api.send(
        "chat.setting",
        setting("k1", json!({"kind": "ultracode", "isOn": true})),
    )
    .await;
    api.send(
        "chat.setting",
        setting("k2", json!({"kind": "ultracode", "isOn": false})),
    )
    .await;
    api.idle(std::time::Duration::from_millis(50)).await;
    api.switches(true, false).await;
    held.notify_one();
    assert!(api.answer().await.is_ok());
    assert_eq!(api.answer().await, forbidden(PhoneCapability::FullAccess));
    assert_eq!(
        api.chats.doing.controls(),
        [("k1".to_owned(), DesktopAction::SetUltracode { is_on: true })]
    );
}

#[tokio::test(start_paused = true)]
async fn a_terminal_screen_is_refused_and_any_other_slash_command_goes() {
    let mut api = doing_more().await;
    api.switches(true, true).await;
    api.chats.set(chat(), live(PermissionModeId::Default));
    for (key, text) in [("s1", "/config"), ("s2", "/login now"), ("s3", "/MCP")] {
        assert_eq!(
            api.call(
                "chat.command",
                command(key, json!({"kind": "send", "text": text}))
            )
            .await,
            Err(ApiError::Unsupported {
                what: "terminalMenu".to_owned()
            }),
            "{text}"
        );
    }
    assert!(api.chats.commands().is_empty());
    api.call(
        "chat.command",
        command(
            "s4",
            json!({"kind": "send", "text": "/compact keep the plan"}),
        ),
    )
    .await
    .unwrap();
    assert_eq!(api.chats.commands().len(), 1);
    assert_eq!(
        recorded(&api, RemoteAction::SlashCommand).await,
        [
            RemoteOutcome::Refused,
            RemoteOutcome::Refused,
            RemoteOutcome::Refused,
            RemoteOutcome::Succeeded
        ]
    );
    let start = json!({"account": chat().instance, "folder": "f-app", "key": "n1",
        "text": "/permissions"});
    assert_eq!(
        api.call("chat.start", start).await,
        Err(ApiError::Unsupported {
            what: "terminalMenu".to_owned()
        })
    );
    assert!(api.chats.starts().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_effort_a_dropped_message_and_sending_again_go_as_the_conversation_stands() {
    let mut api = doing_more().await;
    api.switches(true, true).await;
    let mut state = live(PermissionModeId::Default);
    state.controls.efforts = vec!["low".to_owned(), "high".to_owned()];
    state.queued = vec![crate::remote::api::QueuedWhole {
        id: "q1".to_owned(),
        text: "later".to_owned(),
        images: Vec::new(),
    }];
    api.chats.set(chat(), state);
    let effort =
        |key: &str, level: &str| command(key, json!({"kind": "setEffort", "level": level}));
    api.call("chat.command", effort("e1", "high"))
        .await
        .unwrap();
    assert_eq!(
        api.call("chat.command", effort("e2", "max")).await,
        Err(ApiError::Unsupported {
            what: "effort".to_owned()
        })
    );
    let drop = |entry: &str| command("d1", json!({"kind": "unqueue", "entry": entry}));
    assert_eq!(
        api.call("chat.command", drop("q9")).await,
        Err(ApiError::NotFound {
            what: Missing::Item
        })
    );
    api.call("chat.command", drop("q1")).await.unwrap();
    api.call("chat.command", command("r1", json!({"kind": "retry"})))
        .await
        .unwrap();
    assert_eq!(api.chats.commands().len(), 3);
    assert_eq!(
        recorded(&api, RemoteAction::SetEffort).await,
        [RemoteOutcome::Succeeded, RemoteOutcome::Refused]
    );
}

#[tokio::test(start_paused = true)]
async fn a_setting_goes_only_as_the_conversation_offers_it() {
    let mut api = doing_more().await;
    api.switches(true, true).await;
    api.chats.show_desktop(Some(desktop()));
    api.call(
        "chat.setting",
        setting("k1", json!({"kind": "outputStyle", "name": "Explanatory"})),
    )
    .await
    .unwrap();
    assert_eq!(
        api.call(
            "chat.setting",
            setting("k2", json!({"kind": "outputStyle", "name": "Pirate"}))
        )
        .await,
        Err(ApiError::Unsupported {
            what: "outputStyle".to_owned()
        })
    );
    assert_eq!(
        api.call(
            "chat.setting",
            setting("k3", json!({"kind": "reconnectMcp", "server": "unknown"}))
        )
        .await,
        Err(ApiError::Unsupported {
            what: "server".to_owned()
        })
    );
    let blocked = cm_proto::ApiError::new(ErrorCode::EngineNotAuthorized, "x")
        .with_param("engine", "desktop");
    api.chats.doing.refuse("control", blocked);
    let engine = api
        .call(
            "chat.setting",
            setting("k4", json!({"kind": "engine", "engine": "desktop"})),
        )
        .await;
    assert!(
        matches!(engine, Err(ApiError::EngineBlocked { .. })),
        "{engine:?}"
    );
    api.chats.show_desktop(None);
    assert_eq!(
        api.call(
            "chat.setting",
            setting("k5", json!({"kind": "fast", "isOn": true}))
        )
        .await,
        Err(ApiError::NotFound {
            what: Missing::Conversation
        })
    );
    assert_eq!(api.chats.doing.controls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn only_a_task_that_runs_stops_and_files_are_those_a_mention_holds() {
    let mut api = doing_more().await;
    api.chats.show_desktop(Some(desktop()));
    let stop = |task: &str| json!({"chat": chat_json(), "task": task, "key": "t1"});
    assert_eq!(
        api.call("chat.stopTask", stop("a")).await,
        Err(ApiError::NotFound {
            what: Missing::Task
        }),
        "it is done already"
    );
    api.call("chat.stopTask", stop("b")).await.unwrap();
    assert_eq!(api.chats.doing.controls().len(), 1);

    let mut listed: Vec<String> = (0..20).map(|n| format!("src/file{n}.rs")).collect();
    listed.insert(0, "bad\"name.rs".to_owned());
    listed.insert(1, "notes#1.md".to_owned());
    api.chats
        .doing
        .list_files(&listed.iter().map(String::as_str).collect::<Vec<_>>());
    let files = api
        .call("chat.files", json!({"chat": chat_json(), "query": "src/"}))
        .await
        .unwrap();
    let files = files["files"].as_array().unwrap();
    assert_eq!(files.len(), 12);
    assert_eq!(files[0], "src/file0.rs");
}

#[tokio::test(start_paused = true)]
async fn a_conversation_ends_only_where_the_computer_runs_it_for_phones() {
    let mut api = doing_more().await;
    let end = |key: &str| json!({"chat": chat_json(), "key": key});
    api.call("chat.end", end("x1")).await.unwrap();
    assert_eq!(api.chats.doing.ended(), [chat()]);
    api.chats
        .doing
        .refuse("end", crate::chat::open_at("thisComputer"));
    assert_eq!(
        api.call("chat.end", end("x2")).await,
        Err(ApiError::ChatOpen {
            place: OpenPlace::ThisComputer,
            account: None
        })
    );
    api.chats.give_to_crew(chat());
    assert_eq!(
        api.call("chat.end", end("x3")).await,
        Err(ApiError::Unsupported {
            what: "crew".to_owned()
        })
    );
    assert_eq!(api.chats.doing.ended().len(), 1);
    assert_eq!(
        recorded(&api, RemoteAction::EndChat).await,
        [
            RemoteOutcome::Succeeded,
            RemoteOutcome::Failed,
            RemoteOutcome::Refused
        ]
    );
}
