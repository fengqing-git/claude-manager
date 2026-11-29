//! One `claude` for one conversation (docs/daemon-chat/stage2.md, 一段對話一個程序): the app's
//! own engine never starts `claude` on a conversation the daemon's runner runs, in a host or
//! outside one, and `chat.start` never takes up one the app's own `claude` runs; a fork is a
//! conversation of its own either way. Once the other `claude` ended, the conversation may be
//! taken up again.

use cm_client::{ConnectOptions, attach, start_held};
use cm_proto::{
    ApiError, AttachParams, ChatHostRole, ChatHostSlot, ClientKind, ErrorCode, Program,
    TerminalEnv, TtyRequest,
};
use serde_json::json;

use crate::served::{Served, eventually};
use crate::support::{SESSION, file_until};

fn app(served: &Served) -> ConnectOptions {
    ConnectOptions::existing(ClientKind::Gui, served.run.daemon.paths.socket())
}

/// The app's own engine starting `claude` with `args`, as `terminalRegistry.ts` does.
fn claude(served: &Served, args: &[&str]) -> AttachParams {
    AttachParams {
        instance: "Work".into(),
        program: Program::Claude {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        },
        cwd: served.run.project.path().to_str().unwrap().into(),
        tty: Some(TtyRequest {
            cols: 100,
            rows: 30,
            term: "xterm-256color".into(),
        }),
        env: TerminalEnv::default(),
        origin: "Claude Manager".into(),
        clipboard: false,
        sub_session: false,
    }
}

fn terminal_of(host: &str) -> ChatHostSlot {
    ChatHostSlot {
        id: host.into(),
        role: ChatHostRole::Terminal,
    }
}

fn assert_runs_on(error: &ApiError, place: &str) {
    assert_eq!(error.code, ErrorCode::ConversationInUse, "{error:?}");
    assert_eq!(
        error.params.get("place").map(String::as_str),
        Some(place),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_apps_engine_never_takes_up_a_conversation_the_daemon_runs() {
    let served = Served::start().await;
    let (host, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    served.hello(&host, 1, &session).await;

    // A tab on the app's engine, opened on the same conversation: refused before anything starts.
    let tab = served.run.host().await;
    let refused = start_held(
        &app(&served),
        claude(&served, &["--resume", &session]),
        terminal_of(&tab.id),
    )
    .await
    .map(|_| ())
    .unwrap_err();
    assert_runs_on(&refused, "daemon");
    // Nor in a session of its own, outside any host.
    let plain = attach(&app(&served), claude(&served, &["--resume", &session]))
        .await
        .map(|_| ())
        .unwrap_err();
    assert_runs_on(&plain, "daemon");
    assert!(
        !served.run.ctl_file("claude-2.args").exists(),
        "no second `claude` started"
    );

    // A fork writes a conversation of its own.
    let _fork = start_held(
        &app(&served),
        claude(&served, &["--resume", &session, "--fork-session"]),
        terminal_of(&tab.id),
    )
    .await
    .unwrap();
    file_until(&served.run.ctl_file("claude-2.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;

    // Once the daemon's `claude` ended, the app's engine may take the conversation up.
    std::fs::write(served.run.ctl_file("claude-1.exit"), "0").unwrap();
    let again = served.run.host().await;
    eventually(|| async {
        start_held(
            &app(&served),
            claude(&served, &["--resume", &session]),
            terminal_of(&again.id),
        )
        .await
        .is_ok()
    })
    .await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemons_engine_never_takes_up_a_conversation_the_apps_claude_runs() {
    let served = Served::start().await;
    let app_tab = served.run.host().await;
    let _claude = start_held(
        &app(&served),
        claude(&served, &["--resume", SESSION]),
        terminal_of(&app_tab.id),
    )
    .await
    .unwrap();
    file_until(&served.run.ctl_file("claude-1.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;

    // Its plugin has not named the session yet: the command line already says which it is.
    let tab = served.run.host().await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let refused = served.start_in(&tab.id, resume.clone()).await.unwrap_err();
    assert_runs_on(&refused, "app");
    assert!(
        !served.run.ctl_file("claude-2.args").exists(),
        "the daemon started no `claude` of its own"
    );

    // Once the app's `claude` ended, the daemon's engine takes the conversation up.
    std::fs::write(served.run.ctl_file("claude-1.exit"), "0").unwrap();
    eventually(|| async {
        let hosts = served.run.hosts().await;
        let host = hosts.iter().find(|listed| listed.id == app_tab.id);
        host.and_then(|host| host.terminal.as_ref())
            .is_some_and(|terminal| {
                !matches!(
                    terminal.state,
                    cm_proto::ChatHostRoleState::Starting | cm_proto::ChatHostRoleState::Running
                )
            })
    })
    .await;
    let started = served.start_in(&tab.id, resume).await.unwrap();
    assert_eq!(started.chat.session, SESSION);
    served.stop().await;
}
