//! The build guard each boot puts in place, and when Claude Code sessions may bring it in their
//! own settings (docs/host-builds.md).

use std::time::Duration;

use cm_instance::{InstanceEvent, StopMode};
use cm_model::BuildPlace;

use crate::fixture::{Fixture, WAIT};

async fn wait_until(condition: impl Fn() -> bool) {
    for _ in 0..100 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(condition());
}

async fn warned(fixture: &mut Fixture, words: &str) {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Ok(InstanceEvent::Warning(message)) = fixture.events.recv().await
                && message.contains(words)
            {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no warning about {words:?}"));
}

#[tokio::test]
async fn sessions_bring_the_guard_only_once_this_boot_put_it_in_place() {
    let mut fixture = Fixture::new().created().await;
    assert!(!fixture.runtime.has_build_guard(), "Linux has not run");
    fixture.hypervisor.os.lock().unwrap().build_install_failures = 1;
    fixture.runtime.ensure_ready().await.unwrap();
    warned(&mut fixture, "cannot put the build guard in place").await;
    assert!(
        !fixture.runtime.has_build_guard(),
        "a prefix naming a program that is not there would fail every command"
    );

    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    assert!(fixture.runtime.has_build_guard());
    assert_eq!(
        fixture.hypervisor.os.lock().unwrap().build_place.as_deref(),
        Some("host")
    );

    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    assert!(!fixture.runtime.has_build_guard(), "Linux stopped");
    fixture.hypervisor.os.lock().unwrap().build_install_failures = 1;
    fixture.runtime.ensure_ready().await.unwrap();
    assert!(
        !fixture.runtime.has_build_guard(),
        "an earlier boot's guard does not count"
    );
}

#[tokio::test]
async fn a_change_that_fails_leaves_the_guard_this_boot_put_in_place() {
    let mut fixture = Fixture::new().ready().await;
    assert!(fixture.runtime.has_build_guard());
    fixture.drain_events();

    fixture.hypervisor.os.lock().unwrap().build_install_failures = 1;
    fixture.runtime.set_build_place(BuildPlace::Linux);
    warned(&mut fixture, "cannot change where builds run").await;
    assert!(fixture.runtime.has_build_guard());

    fixture.runtime.set_build_place(BuildPlace::Linux);
    let os = std::sync::Arc::clone(&fixture.hypervisor.os);
    wait_until(|| os.lock().unwrap().build_place.as_deref() == Some("linux")).await;
    assert!(fixture.runtime.has_build_guard());
}
