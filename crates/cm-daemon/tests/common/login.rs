//! An account that asks to sign in, the way Claude Code does.

use cm_client::{Client, Session, SessionEvent, attach};
use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{AttachParams, Program, StartInstance, TerminalEnv, TtyRequest};
use tempfile::TempDir;

use super::real::RealDaemon;
use super::{create_instance, project_dir, share};

/// The link as Claude Code opens it, with its redirect to the listener inside Linux.
pub const SIGN_IN: &str = "https://claude.ai/oauth/authorize?code=true&client_id=CLIENT\
    &response_type=code&redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback\
    &scope=user%3Ainference&code_challenge=CHALLENGE-SECRET&state=STATE-SECRET";
/// The same link with Claude Code's manual redirect, as the daemon hands it on.
pub const SIGN_IN_ELSEWHERE: &str = "https://claude.ai/oauth/authorize?code=true&client_id=CLIENT\
    &response_type=code&redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback\
    &scope=user%3Ainference&code_challenge=CHALLENGE-SECRET&state=STATE-SECRET";

/// An account that is running with a shared project folder.
pub async fn running(daemon: &RealDaemon) -> (Client, InstanceId, TempDir) {
    let client = daemon.client().await;
    let proxy = daemon.proxy(&client, "local").await;
    let view = create_instance(&client, "Work", Some(proxy)).await;
    let project = project_dir();
    share(&client, project.path(), view.instance.id).await;
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    (client, view.instance.id, project)
}

/// A terminal session that asks to open `url`, then waits like Claude Code does.
pub async fn ask_to_sign_in(daemon: &RealDaemon, project: &std::path::Path, url: &str) -> Session {
    let params = AttachParams {
        instance: "Work".into(),
        program: Program::Shell {
            argv: Some(vec!["osc-wait".into(), url.into()]),
        },
        cwd: project.to_str().unwrap().into(),
        tty: Some(TtyRequest {
            cols: 80,
            rows: 24,
            term: String::new(),
        }),
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    };
    let mut session = attach(&daemon.daemon.options(), params).await.unwrap();
    // The sequence never reaches the terminal; only what follows it does.
    loop {
        match session.next_event().await.unwrap() {
            SessionEvent::Stdout(bytes) => {
                assert!(!String::from_utf8_lossy(&bytes).contains("7701"));
                break;
            }
            SessionEvent::Failed(error) => panic!("{error:?}"),
            _ => {}
        }
    }
    session
}
