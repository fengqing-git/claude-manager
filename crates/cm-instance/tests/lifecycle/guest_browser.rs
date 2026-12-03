//! Google Chrome as an account's browser in Linux: wiring on every boot, its own setup
//! step, installation in the background later, and nothing at all without the setting.

use std::time::Duration;

use cm_instance::{
    InstanceEvent, InstanceState, ProvisionStep, Provisioning, SessionCommand, StopMode,
};

use crate::fixture::{Fixture, WAIT, collect};
use crate::is_done;

fn with_chrome() -> Fixture {
    Fixture::with(|spec| spec.guest_browser = true)
}

/// Every step provisioning reported until it settled.
async fn steps(fixture: &Fixture) -> Vec<ProvisionStep> {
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
    steps
}

async fn wait_for_chrome(fixture: &Fixture) {
    tokio::time::timeout(WAIT, async {
        while !fixture.hypervisor.os.lock().unwrap().is_chrome_installed {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

fn installs(fixture: &Fixture) -> usize {
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .count("# cm-browser: install\n")
}

#[tokio::test]
async fn setup_wires_the_browser_first_and_installs_chrome_as_its_last_step() {
    let fixture = with_chrome().ready().await;
    let seen = steps(&fixture).await;
    assert_eq!(seen.last(), Some(&ProvisionStep::Browser), "{seen:?}");
    let os = fixture.hypervisor.os.lock().unwrap();
    assert!(os.is_browser_wired && os.is_chrome_installed);
    let position = |needle: &str| {
        os.scripts
            .iter()
            .position(|script| script.contains(needle))
            .unwrap_or_else(|| panic!("no {needle}"))
    };
    let wired = position("# cm-browser: wire\n");
    let packages = position("# cm-packages: ");
    let provisioned = position("> /var/lib/cm/provisioned");
    let chrome = position("# cm-browser: install\n");
    assert!(wired < packages && provisioned < chrome);
    assert_eq!(os.count("# cm-browser: wire\n"), 1);
    assert_eq!(os.count("# cm-browser: install\n"), 1);
}

#[tokio::test]
async fn claude_sessions_do_not_wait_for_chrome() {
    let fixture = with_chrome();
    fixture.hypervisor.os.lock().unwrap().chrome_install_time = WAIT * 2;
    let fixture = fixture.ready().await;
    fixture
        .wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Running(ProvisionStep::Browser)
                }
            )
        })
        .await;
    let session = fixture
        .session(SessionCommand::Claude(vec!["--version".into()]), true)
        .await;
    let (output, ..) = collect(session).await;
    assert_eq!(output, b"claude --version\n");
    assert!(!is_done(&fixture.state()), "Chrome is still installing");
    fixture.runtime.stop(StopMode::Force).await.unwrap();
}

#[tokio::test]
async fn a_chrome_that_cannot_be_installed_blocks_nothing_and_the_next_boot_tries_again() {
    let fixture = with_chrome();
    fixture.hypervisor.os.lock().unwrap().chrome_failures = 1;
    let mut fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    let session = fixture
        .session(SessionCommand::Claude(vec!["--version".into()]), true)
        .await;
    let (output, ..) = collect(session).await;
    assert_eq!(output, b"claude --version\n");
    let mut warnings = Vec::new();
    while let Ok(event) = fixture.events.try_recv() {
        if let InstanceEvent::Warning(message) = event {
            warnings.push(message);
        }
    }
    assert!(
        warnings.iter().any(|message| message
            .starts_with("cannot install Google Chrome: Google Chrome cannot be used")),
        "{warnings:?}"
    );
    assert!(!fixture.hypervisor.os.lock().unwrap().is_chrome_installed);
    assert_eq!(installs(&fixture), 1);

    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    assert!(is_done(&fixture.state()), "setup does not run again");
    wait_for_chrome(&fixture).await;
    assert_eq!(installs(&fixture), 2);

    // Once there, a boot only looks.
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    let looked = |fixture: &Fixture| {
        fixture
            .hypervisor
            .os
            .lock()
            .unwrap()
            .count("# cm-browser: status\n")
    };
    let before = looked(&fixture);
    fixture.runtime.ensure_ready().await.unwrap();
    tokio::time::timeout(WAIT, async {
        while looked(&fixture) == before {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(installs(&fixture), 2);
}

#[tokio::test]
async fn an_account_without_a_guest_browser_hears_nothing_of_it() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    fixture.wait_for(is_done).await;
    let os = fixture.hypervisor.os.lock().unwrap();
    // Each boot only takes away wiring the disk may have brought along.
    assert_eq!(os.count("# cm-browser: leftover\n"), 2);
    assert_eq!(os.count("# cm-browser: wire\n"), 0);
    assert_eq!(os.count("# cm-browser: status\n"), 0);
    assert_eq!(os.count("# cm-browser: install\n"), 0);
    assert!(!os.is_browser_wired && !os.is_chrome_installed);
}

#[tokio::test]
async fn the_wiring_follows_the_setting_while_linux_runs() {
    let fixture = Fixture::new().created().await;
    // Kept while Linux is off, and applied by the boot.
    fixture.runtime.set_guest_browser(false).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    fixture.wait_for(is_done).await;
    assert!(!fixture.hypervisor.os.lock().unwrap().is_browser_wired);

    fixture.runtime.set_guest_browser(true).await.unwrap();
    {
        let os = fixture.hypervisor.os.lock().unwrap();
        assert!(os.is_browser_wired);
        assert_eq!(os.count("# cm-browser: install\n"), 0, "wiring alone");
    }
    fixture.runtime.set_guest_browser(false).await.unwrap();
    assert!(!fixture.hypervisor.os.lock().unwrap().is_browser_wired);

    fixture.runtime.set_guest_browser(true).await.unwrap();
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    // A later boot of a Linux set up before installs the missing Chrome by itself.
    wait_for_chrome(&fixture).await;
    assert!(fixture.hypervisor.os.lock().unwrap().is_browser_wired);
}
