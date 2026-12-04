//! Claude Desktop's once-a-day update: never while its window waits, in the background after a
//! boot instead, given up for an opening that has to install something, and not tried again
//! for a day once it failed.

use std::time::Duration;

use cm_instance::{DesktopAssets, DesktopButtons, InstanceEvent, StopMode};
use cm_model::DesktopApp;

use crate::fixture::{Fixture, WAIT, collect};
use crate::is_done;

fn runs(fixture: &Fixture, name: &str) -> usize {
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .count(&format!("# cm-desktop: {name}\n"))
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

/// Opens Claude Desktop as its window does, which must not take long.
async fn open(fixture: &Fixture, assets: &DesktopAssets) {
    tokio::time::timeout(
        WAIT,
        fixture
            .runtime
            .install_desktop(assets, DesktopApp::Claude, &mut |_| {}),
    )
    .await
    .expect("opening waited")
    .unwrap();
}

async fn reboot(fixture: &Fixture) {
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
}

/// Claude Desktop installed by a first opening, with a day gone by since apt last looked.
async fn installed_and_due(directory: &tempfile::TempDir) -> (Fixture, DesktopAssets) {
    let shipped = assets(directory, b"\x7fELF the display program");
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    open(&fixture, &shipped).await;
    assert_eq!(runs(&fixture, "install"), 1);
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .is_claude_desktop_update_due = true;
    (fixture, shipped)
}

#[tokio::test]
async fn opening_never_waits_for_a_newer_claude_desktop_which_a_later_boot_looks_for() {
    let directory = tempfile::tempdir().unwrap();
    let (mut fixture, shipped) = installed_and_due(&directory).await;
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .claude_desktop_update_time = WAIT * 2;
    open(&fixture, &shipped).await;
    assert_eq!(runs(&fixture, "update"), 0, "opening does not update");
    assert_eq!(runs(&fixture, "install"), 1, "nor installs what is current");

    // The next boot looks, in the background, and an opening meanwhile does not wait for it.
    reboot(&fixture).await;
    wait_until(|| runs(&fixture, "update") == 1).await;
    open(&fixture, &shipped).await;
    assert_eq!(runs(&fixture, "install"), 1);

    // One that has to install something stops it, without a warning.
    let newer = assets(&directory, b"\x7fELF a newer display program");
    open(&fixture, &newer).await;
    assert_eq!(runs(&fixture, "install"), 2);
    let warned = fixture.drain_events().into_iter().any(|event| {
        matches!(&event, InstanceEvent::Warning(text) if text.contains("update Claude Desktop"))
    });
    assert!(!warned);
    fixture.runtime.stop(StopMode::Force).await.unwrap();
}

#[tokio::test]
async fn an_update_that_failed_is_not_tried_again_for_a_day() {
    let directory = tempfile::tempdir().unwrap();
    let (mut fixture, shipped) = installed_and_due(&directory).await;
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .claude_desktop_update_failures = 1;
    reboot(&fixture).await;
    wait_until(|| runs(&fixture, "update") == 1).await;
    tokio::time::timeout(WAIT, async {
        loop {
            if let Ok(InstanceEvent::Warning(text)) = fixture.events.recv().await
                && text.starts_with("cannot update Claude Desktop")
            {
                return;
            }
        }
    })
    .await
    .expect("the failure is told");

    // Neither the next boot nor an opening tries again.
    reboot(&fixture).await;
    open(&fixture, &shipped).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(runs(&fixture, "update"), 1);
    assert!(
        fixture
            .hypervisor
            .os
            .lock()
            .unwrap()
            .is_claude_desktop_update_due
    );
}

#[tokio::test]
async fn a_linux_without_claude_desktop_has_nothing_updated() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .is_claude_desktop_update_due = true;
    reboot(&fixture).await;
    wait_until(|| runs(&fixture, "status") >= 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(runs(&fixture, "update"), 0);
}

#[tokio::test]
async fn an_update_cut_short_by_a_stop_is_tried_again_at_the_next_boot() {
    let directory = tempfile::tempdir().unwrap();
    let (fixture, _) = installed_and_due(&directory).await;
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .claude_desktop_update_time = WAIT * 2;
    reboot(&fixture).await;
    wait_until(|| runs(&fixture, "update") == 1).await;
    // The fake guest takes the check as done once the update starts; this one never ends.
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .is_claude_desktop_update_due = true;
    reboot(&fixture).await;
    wait_until(|| runs(&fixture, "update") == 2).await;
    fixture.runtime.stop(StopMode::Force).await.unwrap();
}

fn is_due(fixture: &Fixture) -> bool {
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .is_claude_desktop_update_due
}

/// As when the account starts because Claude Desktop is opened: its window is there before
/// the update after the boot gets going. The update still downloads, and the session's end
/// installs it.
#[tokio::test]
async fn an_update_held_back_by_an_open_window_installs_once_the_window_closes() {
    let directory = tempfile::tempdir().unwrap();
    let (fixture, _) = installed_and_due(&directory).await;
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .claude_desktop_status_delay = Duration::from_millis(500);
    reboot(&fixture).await;
    let session = fixture
        .runtime
        .open_desktop_session(DesktopButtons::Hidden)
        .await
        .unwrap();
    wait_until(|| runs(&fixture, "update") == 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(is_due(&fixture), "downloaded, left to install");
    assert_eq!(runs(&fixture, "update"), 1);

    session.input().eof().await.unwrap();
    collect(session).await;
    wait_until(|| runs(&fixture, "update") == 2).await;
    wait_until(|| !is_due(&fixture)).await;
    fixture.runtime.stop(StopMode::Force).await.unwrap();
}

#[tokio::test]
async fn closing_a_window_with_nothing_due_updates_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let (fixture, _) = installed_and_due(&directory).await;
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .is_claude_desktop_update_due = false;
    let session = fixture
        .runtime
        .open_desktop_session(DesktopButtons::Hidden)
        .await
        .unwrap();
    let looked = runs(&fixture, "status");
    session.input().eof().await.unwrap();
    collect(session).await;
    wait_until(|| runs(&fixture, "status") > looked).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(runs(&fixture, "update"), 0);
}
