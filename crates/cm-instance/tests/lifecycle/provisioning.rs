//! First-time setup: retries, waiting `claude` sessions, step reporting.

use std::time::Duration;

use cm_instance::{
    ExitStatus, InstallProgress, InstanceEvent, InstanceState, ProvisionStep, Provisioning,
    SessionCommand,
};

use crate::fixture::{Fixture, WAIT, accepting_socks, collect, proxy_at};
use crate::is_done;

#[tokio::test]
async fn claude_sessions_wait_for_provisioning_and_retry_it_once() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().package_failures = 1;
    let fixture = fixture.ready().await;
    let failed = fixture
        .wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Failed(_)
                }
            )
        })
        .await;
    assert!(format!("{failed:?}").contains("installing packages"));
    // Shells work while Claude Code is missing.
    let (output, ..) = collect(fixture.session(SessionCommand::Shell, true).await).await;
    assert_eq!(output, b"login shell\n");
    let session = fixture
        .session(SessionCommand::Claude(vec!["--version".into()]), true)
        .await;
    assert!(is_done(&fixture.state()));
    let (output, _, status) = collect(session).await;
    assert_eq!(output, b"claude --version\n");
    assert_eq!(status, ExitStatus::Code(0));
}

#[tokio::test]
async fn provisioning_retries_when_the_proxy_turns_healthy() {
    let proxy = accepting_socks().await;
    let fixture = Fixture::with(|spec| spec.proxy = Some(proxy_at(proxy)));
    fixture.hypervisor.os.lock().unwrap().package_failures = 1;
    let fixture = fixture.ready().await;
    fixture
        .wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Failed(_)
                }
            )
        })
        .await;
    fixture.runtime.net().probe().await.unwrap();
    fixture.wait_for(is_done).await;
    assert_eq!(
        fixture
            .hypervisor
            .os
            .lock()
            .unwrap()
            .count("# cm-packages: network"),
        2
    );
}

#[tokio::test]
async fn provisioning_reports_its_steps() {
    let fixture = Fixture::new().ready().await;
    let mut state = fixture.runtime.state();
    let mut steps = Vec::new();
    tokio::time::timeout(WAIT, async {
        loop {
            if let InstanceState::Ready { provisioning } = state.borrow_and_update().clone() {
                match provisioning {
                    Provisioning::Running(step) if steps.last() != Some(&step) => steps.push(step),
                    Provisioning::Done => break,
                    _ => {}
                }
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(!steps.is_empty(), "no provisioning step was observed");
    // Steps may be coalesced by the watch channel, but never reordered.
    let order = [
        ProvisionStep::System,
        ProvisionStep::Packages,
        ProvisionStep::ClaudeCode,
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| order.iter().position(|known| known == step).unwrap())
        .collect();
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "{steps:?}"
    );
}

#[tokio::test]
async fn claude_sessions_give_up_after_one_failed_retry() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().package_failures = 2;
    let fixture = fixture.ready().await;
    fixture
        .wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Failed(_)
                }
            )
        })
        .await;
    let error = fixture
        .runtime
        .open_session(cm_instance::SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Claude(Vec::new()),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await
        .unwrap_err();
    assert!(
        matches!(&error, cm_instance::InstanceError::ProvisioningFailed(message) if message.contains("installing packages")),
        "{error:?}"
    );
    assert_eq!(
        fixture
            .hypervisor
            .os
            .lock()
            .unwrap()
            .count("# cm-packages: network"),
        2
    );
}

/// Everything published on `install_progress` until provisioning settles.
async fn watch_install(fixture: &Fixture) -> Vec<InstallProgress> {
    let mut progress = fixture.runtime.install_progress();
    let mut state = fixture.runtime.state();
    let mut seen = Vec::new();
    loop {
        if let Some(current) = *progress.borrow_and_update() {
            seen.push(current);
        }
        let is_settled = matches!(
            &*state.borrow_and_update(),
            InstanceState::Ready {
                provisioning: Provisioning::Done | Provisioning::Failed(_)
            }
        );
        if is_settled {
            return seen;
        }
        tokio::select! {
            changed = progress.changed() => changed.unwrap(),
            changed = state.changed() => changed.unwrap(),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_stalled_download_is_killed_and_retried() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().install_stalls = 1;
    let mut fixture = fixture.ready().await;
    let started = tokio::time::Instant::now();
    let seen = tokio::time::timeout(Duration::from_secs(3600), watch_install(&fixture))
        .await
        .unwrap();
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
    // Nothing arrived for the whole stall window, then a 10 s pause.
    assert!(
        started.elapsed() >= Duration::from_secs(190),
        "{:?}",
        started.elapsed()
    );
    {
        let os = fixture.hypervisor.os.lock().unwrap();
        assert_eq!(os.installer_runs(), 2);
        assert_eq!(os.signals, ["KILL"]);
    }
    assert!(
        seen.iter()
            .any(|progress| progress.attempt == 1 && progress.retry_in.is_none())
    );
    assert!(seen.iter().any(|progress| {
        progress.attempt == 1 && progress.retry_in == Some(Duration::from_secs(10))
    }));
    assert!(seen.iter().any(|progress| progress.attempt == 2));
    assert_eq!(*fixture.runtime.install_progress().borrow(), None);
    let warned = fixture.drain_events().into_iter().any(|event| {
        matches!(&event, InstanceEvent::Warning(text) if text.contains("the download stalled"))
    });
    assert!(warned);
}

#[tokio::test(start_paused = true)]
async fn failed_installs_are_retried_after_growing_pauses() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().install_failures = 2;
    let fixture = fixture.ready().await;
    let started = tokio::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(3600), watch_install(&fixture))
        .await
        .unwrap();
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
    // 10 s after the first failure, 20 s after the second.
    let elapsed = started.elapsed();
    assert!(
        (Duration::from_secs(30)..Duration::from_secs(40)).contains(&elapsed),
        "{elapsed:?}"
    );
    let os = fixture.hypervisor.os.lock().unwrap();
    assert_eq!(os.installer_runs(), 3);
    assert!(os.signals.is_empty());
}

#[tokio::test(start_paused = true)]
async fn installation_gives_up_after_six_attempts() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().install_failures = 6;
    let fixture = fixture.ready().await;
    tokio::time::timeout(Duration::from_secs(3600), watch_install(&fixture))
        .await
        .unwrap();
    let InstanceState::Ready {
        provisioning: Provisioning::Failed(message),
    } = fixture.state()
    else {
        panic!("{:?}", fixture.state());
    };
    assert!(message.contains("installing Claude Code"), "{message}");
    assert!(message.contains("attempt 6 of 6"), "{message}");
    assert!(message.contains("Download timed out"), "{message}");
    assert_eq!(fixture.hypervisor.os.lock().unwrap().installer_runs(), 6);
    assert_eq!(*fixture.runtime.install_progress().borrow(), None);
}
