//! Simulated accounts set Claude Code up after their first start the way real ones do:
//! pending, then system, packages, and Claude Code with download progress, then done. `claude`
//! sessions wait for it; shells don't.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use cm_client::{SessionEvent, attach};
use cm_proto::method;
use cm_proto::{
    AttachParams, BootPhase, Event, InstanceState, Program, SetupState, SetupStep, StartInstance,
    StopInstance, TerminalEnv,
};
use common::{TestDaemon, next_event, project_dir, ready_instance, share};

/// What a session sent, apart from its output.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Progress(BootPhase),
    Ready,
}

async fn run(daemon: &TestDaemon, program: Program, cwd: &Path) -> (Vec<Seen>, String) {
    let params = AttachParams {
        instance: "Work".into(),
        program,
        cwd: cwd.to_str().unwrap().into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    };
    let mut session = attach(&daemon.options(), params).await.unwrap();
    let (mut seen, mut output) = (Vec::new(), Vec::new());
    loop {
        match tokio::time::timeout(common::WAIT, session.next_event())
            .await
            .unwrap()
            .unwrap()
        {
            SessionEvent::Progress(phase) => seen.push(Seen::Progress(phase)),
            SessionEvent::Ready => seen.push(Seen::Ready),
            SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes) => {
                output.extend_from_slice(&bytes)
            }
            SessionEvent::Exit(_) => return (seen, String::from_utf8(output).unwrap()),
            SessionEvent::Failed(error) => panic!("the session failed: {error:?}"),
            SessionEvent::Clipboard(_) => panic!("this client takes no copies"),
            SessionEvent::ImagePasted { .. } => panic!("this client sent no image"),
            SessionEvent::Notice(_) => {}
        }
    }
}

fn claude() -> Program {
    Program::Claude {
        args: vec!["--version".into()],
    }
}

fn shell() -> Program {
    Program::Shell {
        argv: Some(vec!["echo".into(), "shell-ok".into()]),
    }
}

/// The setup state without its download progress.
fn step_of(setup: &SetupState) -> SetupState {
    match setup {
        SetupState::Running { step, .. } => SetupState::Running {
            step: *step,
            progress: None,
        },
        other => other.clone(),
    }
}

#[tokio::test]
async fn simulated_accounts_set_up_claude_code_like_real_ones() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    share(&client, project.path(), id).await;
    let mut events = client.subscribe(None).await.unwrap();

    let status = client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    assert_eq!(status.state, InstanceState::Running);
    // While setup runs, a shell opens at once and `claude` waits for it.
    let (seen, output) = run(&daemon, shell(), project.path()).await;
    assert_eq!(seen, [Seen::Ready]);
    assert_eq!(output, "shell-ok\n");
    let (seen, output) = run(&daemon, claude(), project.path()).await;
    assert_eq!(
        seen,
        [Seen::Progress(BootPhase::FirstTimeSetup), Seen::Ready]
    );
    assert_eq!(output, "fake claude --version\n");

    let mut steps: Vec<SetupState> = Vec::new();
    let mut has_progress = false;
    while steps.last() != Some(&SetupState::Done) {
        let event = next_event(
            &mut events,
            |event| matches!(event, Event::InstanceStatus(change) if change.instance == id),
        )
        .await;
        let Event::InstanceStatus(change) = event else {
            unreachable!()
        };
        let Some(setup) = change.status.setup else {
            continue;
        };
        has_progress |= matches!(
            setup,
            SetupState::Running {
                progress: Some(_),
                ..
            }
        );
        let step = step_of(&setup);
        if steps.last() != Some(&step) {
            steps.push(step);
        }
    }
    let running = |step| SetupState::Running {
        step,
        progress: None,
    };
    let mut expected = vec![
        SetupState::Pending,
        running(SetupStep::System),
        running(SetupStep::Packages),
        running(SetupStep::ClaudeCode),
    ];
    // Google Chrome in Linux is macOS's alone.
    if cfg!(target_os = "macos") {
        expected.push(running(SetupStep::Browser));
    }
    expected.push(SetupState::Done);
    assert_eq!(steps, expected);
    assert!(has_progress, "the download shows its progress");
    let (seen, _) = run(&daemon, claude(), project.path()).await;
    assert_eq!(seen, [Seen::Ready], "no waiting once set up");

    // Like Linux, a simulated account stays set up across restarts.
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    let status = client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    assert_eq!(status.setup, Some(SetupState::Done));
    daemon.stop().await;
}
