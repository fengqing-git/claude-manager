//! The Claude Code release an account is held to: installed exactly, Claude Code's own updates
//! off while held, enforced at every boot, changed at the next boot, and a release that does
//! not exist failing once by name.

use cm_instance::{
    ClaudeCodeState, InstanceError, InstanceState, Provisioning, SessionCommand, SessionRequest,
    StopMode,
};
use cm_model::ClaudeVersion;

use crate::fixture::{Fixture, WAIT};
use crate::is_done;

fn version(text: &str) -> ClaudeVersion {
    ClaudeVersion::parse(text).unwrap()
}

fn pinned_to(text: &str) -> Fixture {
    Fixture::with(|spec| spec.claude_version = Some(version(text)))
}

impl Fixture {
    fn installed(&self) -> Option<String> {
        self.hypervisor.os.lock().unwrap().claude_version.clone()
    }

    fn pin_record(&self) -> Option<String> {
        self.hypervisor.os.lock().unwrap().claude_pin.clone()
    }

    fn installer_runs(&self) -> usize {
        self.hypervisor.os.lock().unwrap().installer_runs()
    }

    fn system_steps(&self) -> usize {
        self.hypervisor.os.lock().unwrap().count("usermod -aG")
    }

    async fn claude_code(&self, wanted: ClaudeCodeState) {
        let mut state = self.runtime.claude_code();
        let reached = tokio::time::timeout(
            WAIT,
            state.wait_for(|state| state.as_ref() == Some(&wanted)),
        )
        .await
        .is_ok();
        assert!(reached, "Claude Code is {:?}", *state.borrow());
    }

    async fn restart(&self) {
        self.runtime.stop(StopMode::Graceful).await.unwrap();
        self.runtime.ensure_ready().await.unwrap();
        self.wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Done | Provisioning::Unreleased(_)
                }
            )
        })
        .await;
    }
}

fn state(installed: Option<&str>, pinned: Option<&str>) -> ClaudeCodeState {
    ClaudeCodeState {
        version: installed.map(str::to_owned),
        pinned: pinned.map(version),
    }
}

#[tokio::test]
async fn a_pinned_account_installs_exactly_its_release_with_updates_off() {
    let fixture = pinned_to("2.1.325").ready().await;
    fixture.wait_for(is_done).await;
    assert_eq!(fixture.installed().as_deref(), Some("2.1.325"));
    assert_eq!(fixture.pin_record().as_deref(), Some("2.1.325"));
    assert_eq!(fixture.installer_runs(), 1);
    fixture
        .claude_code(state(Some("2.1.325"), Some("2.1.325")))
        .await;
}

#[tokio::test]
async fn every_boot_puts_the_pinned_release_back_when_another_runs() {
    let fixture = pinned_to("2.1.325").ready().await;
    fixture.wait_for(is_done).await;
    assert_eq!(fixture.system_steps(), 1);

    fixture.restart().await;
    assert_eq!(
        fixture.installer_runs(),
        1,
        "the same release is not installed again"
    );

    // Updated by hand in the meantime (`claude update`, say).
    fixture.hypervisor.os.lock().unwrap().claude_version = Some("2.1.331".into());
    fixture.restart().await;
    assert_eq!(fixture.installer_runs(), 2);
    assert_eq!(fixture.installed().as_deref(), Some("2.1.325"));
    assert_eq!(
        fixture.system_steps(),
        1,
        "only the Claude Code step runs again"
    );
    fixture
        .claude_code(state(Some("2.1.325"), Some("2.1.325")))
        .await;
}

#[tokio::test]
async fn a_new_choice_applies_at_the_next_boot() {
    let fixture = pinned_to("2.1.325").ready().await;
    fixture.wait_for(is_done).await;

    fixture.runtime.set_claude_version(Some(version("2.1.330")));
    // This boot keeps to what it started with.
    fixture
        .claude_code(state(Some("2.1.325"), Some("2.1.325")))
        .await;
    assert_eq!(fixture.pin_record().as_deref(), Some("2.1.325"));

    fixture.restart().await;
    assert_eq!(fixture.installed().as_deref(), Some("2.1.330"));
    assert_eq!(fixture.pin_record().as_deref(), Some("2.1.330"));
    fixture
        .claude_code(state(Some("2.1.330"), Some("2.1.330")))
        .await;

    // The latest again: the record goes, so Claude Code updates itself; nothing is installed.
    fixture.runtime.set_claude_version(None);
    let runs = fixture.installer_runs();
    fixture.restart().await;
    assert_eq!(fixture.pin_record(), None);
    assert_eq!(fixture.installer_runs(), runs);
    fixture.claude_code(state(Some("2.1.330"), None)).await;
}

#[tokio::test]
async fn an_account_on_the_latest_reports_its_version_without_a_pin() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    assert_eq!(fixture.pin_record(), None);
    fixture.claude_code(state(Some("2.1.999"), None)).await;
    fixture.restart().await;
    fixture.claude_code(state(Some("2.1.999"), None)).await;
    assert_eq!(fixture.installer_runs(), 1);
}

#[tokio::test]
async fn a_release_that_does_not_exist_fails_once_by_name() {
    let fixture = pinned_to("2.1.998");
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .unreleased_claude_versions = vec!["2.1.998".into()];
    let fixture = fixture.ready().await;
    let failed = fixture
        .wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Unreleased(_)
                }
            )
        })
        .await;
    assert_eq!(
        failed,
        InstanceState::Ready {
            provisioning: Provisioning::Unreleased(version("2.1.998"))
        }
    );
    assert_eq!(fixture.installer_runs(), 1, "not retried");

    // A `claude` session learns why at once, without another attempt.
    let refused = fixture
        .runtime
        .open_session(SessionRequest {
            cwd: "/home/tester/project".into(),
            command: SessionCommand::Claude(Vec::new()),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await;
    assert!(
        matches!(refused, Err(InstanceError::ClaudeVersionUnreleased(found)) if found == version("2.1.998")),
        "{:?}",
        refused.err()
    );
    assert_eq!(fixture.installer_runs(), 1);
    // Shells still work.
    let (output, ..) =
        crate::fixture::collect(fixture.session(SessionCommand::Shell, true).await).await;
    assert_eq!(output, b"login shell\n");

    // Choosing a release that exists fixes it at the next boot.
    fixture.runtime.set_claude_version(Some(version("2.1.330")));
    fixture.restart().await;
    fixture.wait_for(is_done).await;
    assert_eq!(fixture.installed().as_deref(), Some("2.1.330"));
}

#[tokio::test]
async fn a_switch_that_leaves_another_version_fails_by_name_and_sessions_give_up() {
    let fixture = pinned_to("2.1.325").ready().await;
    fixture.wait_for(is_done).await;
    fixture.hypervisor.os.lock().unwrap().installs_leave_version = true;
    fixture.runtime.set_claude_version(Some(version("2.1.330")));
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    let failed = fixture
        .wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::SwitchFailed { .. }
                }
            )
        })
        .await;
    let InstanceState::Ready {
        provisioning:
            Provisioning::SwitchFailed {
                version: target,
                message,
            },
    } = failed
    else {
        unreachable!("matched above");
    };
    assert_eq!(target, version("2.1.330"));
    assert!(message.contains("2.1.325"), "{message}");
    let runs = fixture.installer_runs();

    // The retry fails exactly as the first attempt did; the session still hears of it.
    let refused = tokio::time::timeout(
        WAIT,
        fixture.runtime.open_session(SessionRequest {
            cwd: "/home/tester/project".into(),
            command: SessionCommand::Claude(Vec::new()),
            pty: None,
            env: Vec::new(),
            is_task: false,
        }),
    )
    .await
    .expect("the session gives up instead of waiting forever");
    assert!(
        matches!(
            refused,
            Err(InstanceError::ClaudeVersionSwitchFailed { version: found, .. }) if found == version("2.1.330")
        ),
        "{:?}",
        refused.err()
    );
    assert_eq!(fixture.installer_runs(), runs + 1, "one retry");
    assert_eq!(
        fixture.installed().as_deref(),
        Some("2.1.325"),
        "the old one stays"
    );
}
