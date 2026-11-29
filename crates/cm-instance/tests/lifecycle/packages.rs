//! The `Packages` step: the packages that ship with the app first, Debian only as a fallback,
//! apt's sources without source indexes, and how both downloads show their progress.

use std::time::Duration;

use cm_instance::{
    FileProgress, InstallProgress, InstanceEvent, InstanceState, LogSource, Provisioning,
    SessionCommand,
};

use crate::fixture::{Fixture, WAIT, collect};
use crate::is_done;

fn logs(events: &[InstanceEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            InstanceEvent::Log {
                source: LogSource::Provisioning,
                line,
            } => Some(line.clone()),
            _ => None,
        })
        .collect()
}

fn position(scripts: &[String], marker: &str) -> usize {
    scripts
        .iter()
        .position(|script| script.contains(marker))
        .unwrap_or_else(|| panic!("no {marker} script"))
}

#[tokio::test]
async fn bundled_packages_are_installed_without_asking_debian() {
    let mut fixture = Fixture::with_bundled_packages().ready().await;
    fixture.wait_for(is_done).await;
    {
        let os = fixture.hypervisor.os.lock().unwrap();
        assert!(os.packages_installed && os.sources_rewritten);
        assert_eq!(os.count("# cm-packages: offline"), 1);
        assert_eq!(os.count("# cm-packages: network"), 0);
        // The archive went over stdin; three stand-in packages in a tar file.
        assert_eq!(os.uploads.len(), 1);
        assert!(os.uploads[0] >= 3 * 1024, "{:?}", os.uploads);
        assert!(
            os.commands
                .iter()
                .any(|command| command.starts_with("sudo -n sh -c '# cm-packages: offline"))
        );
        let sources = position(&os.scripts, "# cm-packages: sources");
        assert!(sources < position(&os.scripts, "# cm-packages: missing"));
        assert!(sources < position(&os.scripts, "# cm-packages: offline"));
    }
    let lines = logs(&fixture.drain_events());
    assert!(
        lines
            .iter()
            .any(|line| line == "packages: bundled with the app"),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("no more source package indexes")),
        "{lines:?}"
    );
}

#[tokio::test]
async fn an_unexpected_base_image_falls_back_to_debian() {
    let fixture = Fixture::with_bundled_packages();
    fixture.hypervisor.os.lock().unwrap().bundled_failures = 1;
    let mut fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    {
        let os = fixture.hypervisor.os.lock().unwrap();
        assert_eq!(os.count("# cm-packages: offline"), 1);
        assert_eq!(os.count("# cm-packages: network"), 1);
        assert!(
            position(&os.scripts, "# cm-packages: offline")
                < position(&os.scripts, "# cm-packages: network")
        );
    }
    let events = fixture.drain_events();
    assert!(events.iter().any(|event| matches!(
        event,
        InstanceEvent::Warning(text) if text.contains("downloading them from Debian instead") && text.contains("Unmet dependencies")
    )));
    assert!(
        logs(&events)
            .iter()
            .any(|line| line == "packages: Debian through the proxy")
    );
}

#[tokio::test]
async fn without_bundled_packages_the_sources_are_rewritten_before_apt_updates() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    let os = fixture.hypervisor.os.lock().unwrap();
    assert!(
        position(&os.scripts, "# cm-packages: sources")
            < position(&os.scripts, "# cm-packages: network")
    );
    assert!(os.uploads.is_empty());
    assert_eq!(os.count("# cm-packages: offline"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_retry_skips_packages_that_are_already_installed() {
    let fixture = Fixture::with_bundled_packages();
    fixture.hypervisor.os.lock().unwrap().install_failures = 6;
    let fixture = fixture.ready().await;
    fixture
        .wait_for_within(Duration::from_secs(3 * 3600), |state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Failed(_)
                }
            )
        })
        .await;
    // A claude session asks for one more attempt, which now succeeds.
    let (_, _, status) = collect(
        fixture
            .session(SessionCommand::Claude(Vec::new()), true)
            .await,
    )
    .await;
    assert_eq!(status, cm_instance::ExitStatus::Code(0));
    let os = fixture.hypervisor.os.lock().unwrap();
    assert_eq!(os.count("# cm-packages: missing"), 2);
    assert_eq!(os.count("# cm-packages: offline"), 1);
    assert_eq!(os.uploads.len(), 1);
}

/// Everything published on `install_progress` until provisioning settles.
async fn watch_progress(fixture: &Fixture) -> Vec<InstallProgress> {
    let mut progress = fixture.runtime.install_progress();
    let mut state = fixture.runtime.state();
    let mut seen = Vec::new();
    loop {
        if let Some(current) = *progress.borrow_and_update() {
            seen.push(current);
        }
        if is_done(&state.borrow_and_update()) {
            return seen;
        }
        tokio::select! {
            changed = progress.changed() => changed.unwrap(),
            changed = state.changed() => changed.unwrap(),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_debian_fallback_shows_apts_progress() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().network_install_time = Duration::from_secs(5);
    let fixture = fixture.ready().await;
    let seen = tokio::time::timeout(WAIT * 100, watch_progress(&fixture))
        .await
        .unwrap();
    // apt said 1000 bytes and then 50 %.
    assert!(
        seen.iter().any(|progress| progress.file
            == Some(FileProgress {
                done: 500,
                total: 1000
            })),
        "{seen:?}"
    );
    assert_eq!(*fixture.runtime.install_progress().borrow(), None);
}

#[tokio::test(start_paused = true)]
async fn the_installers_download_shows_its_known_size() {
    let fixture = Fixture::with_bundled_packages();
    // One attempt that hangs, so its progress is sampled for a while.
    fixture.hypervisor.os.lock().unwrap().install_stalls = 1;
    let fixture = fixture.ready().await;
    let seen = tokio::time::timeout(Duration::from_secs(3600), watch_progress(&fixture))
        .await
        .unwrap();
    assert!(
        seen.iter().any(|progress| progress.attempt == 1
            && progress.file
                == Some(FileProgress {
                    done: 200,
                    total: 1000
                })),
        "{seen:?}"
    );
    // While waiting to retry, the bar stays where the attempt got.
    assert!(
        seen.iter()
            .filter(|progress| progress.retry_in.is_some())
            .all(|progress| progress.file
                == Some(FileProgress {
                    done: 200,
                    total: 1000
                }))
    );
    assert!(fixture.hypervisor.os.lock().unwrap().download_watchers >= 2);
}
