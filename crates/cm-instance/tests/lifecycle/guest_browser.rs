//! Google Chrome as an account's browser in Linux: wiring on every boot, installation in the
//! background once setup is done and after later boots, a newer one looked for there, every day
//! after that and not while a window waits, and nothing at all without the setting.

use std::time::Duration;

use cm_instance::{
    DesktopAssets, DesktopButtons, DesktopProgress, DesktopSession, InstanceEvent, InstanceState,
    ProvisionStep, Provisioning, SessionCommand, StopMode,
};
use cm_model::DesktopApp;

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
    runs(fixture, "install")
}

/// How many times the script `# cm-browser: <name>` ran.
fn runs(fixture: &Fixture, name: &str) -> usize {
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .count(&format!("# cm-browser: {name}\n"))
}

async fn wait_until(what: impl Fn() -> bool) {
    tokio::time::timeout(WAIT, async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

/// A display program, as the app ships it.
fn assets(directory: &tempfile::TempDir, content: &[u8]) -> DesktopAssets {
    let path = directory.path().join("cm-desktop-display");
    std::fs::write(&path, content).unwrap();
    DesktopAssets::new(path)
}

#[tokio::test]
async fn setup_wires_the_browser_first_and_is_done_before_chrome_comes() {
    let fixture = with_chrome().ready().await;
    let seen = steps(&fixture).await;
    assert_eq!(seen.last(), Some(&ProvisionStep::ClaudeCode), "{seen:?}");
    wait_for_chrome(&fixture).await;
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
async fn setup_and_claude_sessions_do_not_wait_for_chrome() {
    let fixture = with_chrome();
    fixture.hypervisor.os.lock().unwrap().chrome_install_time = WAIT * 2;
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    wait_until(|| installs(&fixture) == 1).await;
    let session = fixture
        .session(SessionCommand::Claude(vec!["--version".into()]), true)
        .await;
    let (output, ..) = collect(session).await;
    assert_eq!(output, b"claude --version\n");
    assert!(is_done(&fixture.state()), "{:?}", fixture.state());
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
    tokio::time::timeout(WAIT, async {
        while !warnings.iter().any(|message: &String| {
            message.starts_with("cannot install Google Chrome: Google Chrome cannot be used")
        }) {
            if let Ok(InstanceEvent::Warning(message)) = fixture.events.recv().await {
                warnings.push(message);
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{warnings:?}"));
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
async fn opening_chrome_never_waits_for_a_newer_one_which_a_later_boot_looks_for() {
    let directory = tempfile::tempdir().unwrap();
    let shipped = assets(&directory, b"\x7fELF the display program");
    let mut fixture = with_chrome().ready().await;
    fixture.wait_for(is_done).await;
    // Installed, then found not to need an update.
    wait_until(|| runs(&fixture, "status") == 2).await;
    {
        let mut os = fixture.hypervisor.os.lock().unwrap();
        os.is_chrome_update_due = true;
        os.chrome_update_time = WAIT * 2;
    }
    let open = |assets: &DesktopAssets| {
        let runtime = &fixture.runtime;
        let assets = assets.clone();
        async move {
            tokio::time::timeout(
                WAIT,
                runtime.install_desktop(&assets, DesktopApp::Chrome, &mut |_| {}),
            )
            .await
            .expect("opening waited")
            .unwrap();
        }
    };
    // Our files come with the first opening; no opening looks for a newer Chrome.
    open(&shipped).await;
    assert_eq!(installs(&fixture), 2, "the packages, then our files");
    open(&shipped).await;
    assert_eq!(installs(&fixture), 2, "once in place, only looked at");
    assert_eq!(runs(&fixture, "update"), 0);

    // The next boot does, in the background, and an opening meanwhile does not wait for it.
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    wait_until(|| runs(&fixture, "update") == 1).await;
    open(&shipped).await;
    assert_eq!(installs(&fixture), 2);

    // One that has to install something stops it: the update gives way, without a warning.
    let newer = assets(&directory, b"\x7fELF a newer display program");
    open(&newer).await;
    assert_eq!(installs(&fixture), 3);
    let warned = fixture.drain_events().into_iter().any(|event| {
        matches!(&event, InstanceEvent::Warning(text) if text.contains("update Google Chrome"))
    });
    assert!(!warned);
    fixture.runtime.stop(StopMode::Force).await.unwrap();
}

/// Stopped while it replaces Chrome's files, dpkg would leave a Chrome that does not start.
#[tokio::test]
async fn an_opening_waits_for_an_update_that_is_replacing_chromes_files() {
    let directory = tempfile::tempdir().unwrap();
    let shipped = assets(&directory, b"\x7fELF the display program");
    let fixture = with_chrome().ready().await;
    fixture.wait_for(is_done).await;
    // Installed, then found not to need an update.
    wait_until(|| runs(&fixture, "status") == 2).await;
    fixture
        .runtime
        .install_desktop(&shipped, DesktopApp::Chrome, &mut |_| {})
        .await
        .unwrap();
    {
        let mut os = fixture.hypervisor.os.lock().unwrap();
        os.is_chrome_update_due = true;
        os.chrome_update_time = Duration::from_secs(60);
    }
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    wait_until(|| runs(&fixture, "update") == 1).await;

    tokio::time::pause();
    let says_installed = |is: bool| fixture.hypervisor.os.lock().unwrap().is_chrome_installed = is;
    // What dpkg says while it is at it.
    says_installed(false);
    let (installed, looked) = (installs(&fixture), runs(&fixture, "status"));
    let mut shown = 0;
    let mut show = |_: DesktopProgress| shown += 1;
    let opening = fixture
        .runtime
        .install_desktop(&shipped, DesktopApp::Chrome, &mut show);
    let updating = async {
        wait_until(|| runs(&fixture, "status") > looked).await;
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert!(fixture.runtime.has_chrome(), "it is only being replaced");
        says_installed(true);
    };
    let (opened, ()) = tokio::join!(opening, updating);
    opened.unwrap();
    assert!(shown > 0, "the window says what it waits for");
    assert_eq!(installs(&fixture), installed, "the update did it all");
    assert_eq!(runs(&fixture, "update"), 1);
    tokio::time::resume();
    fixture.runtime.stop(StopMode::Force).await.unwrap();
}

/// Lets up to two hours of a paused clock go by until `what`.
async fn within_two_hours(what: impl Fn() -> bool) {
    for _ in 0..24 {
        if what() {
            return;
        }
        tokio::time::advance(Duration::from_secs(5 * 60)).await;
        // The clock stands still for as long as any task has something to do.
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(what());
}

/// Chrome's window may stay open for weeks, and Linux with it.
#[tokio::test]
async fn a_linux_that_stays_up_gets_a_newer_chrome_each_day_also_while_its_window_is_open() {
    let fixture = with_chrome().ready().await;
    fixture.wait_for(is_done).await;
    // Installed, then found not to need an update.
    wait_until(|| runs(&fixture, "status") == 2).await;
    let chrome = DesktopSession::new(DesktopApp::Chrome, DesktopButtons::Hidden);
    let session = fixture.runtime.open_desktop_session(chrome).await.unwrap();
    let is_due = || fixture.hypervisor.os.lock().unwrap().is_chrome_update_due;

    tokio::time::pause();
    within_two_hours(|| runs(&fixture, "status") == 3).await;
    assert_eq!(runs(&fixture, "update"), 0, "no day went by yet");
    for updates in 1..=2 {
        fixture.hypervisor.os.lock().unwrap().is_chrome_update_due = true;
        within_two_hours(|| runs(&fixture, "update") == updates && !is_due()).await;
    }
    assert_eq!(fixture.hypervisor.os.lock().unwrap().chromes_running, 1);
    tokio::time::resume();

    let looked = runs(&fixture, "status");
    session.input().eof().await.unwrap();
    collect(session).await;
    wait_until(|| runs(&fixture, "status") > looked).await;
    assert_eq!(runs(&fixture, "update"), 2, "nothing was left to install");
    fixture.runtime.stop(StopMode::Force).await.unwrap();
}

#[tokio::test]
async fn a_linux_without_chrome_is_not_asked_for_a_newer_one() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    tokio::time::pause();
    for _ in 0..3 {
        tokio::time::advance(Duration::from_secs(60 * 60)).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(runs(&fixture, "status"), 0);
}
