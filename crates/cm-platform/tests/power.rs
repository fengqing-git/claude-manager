//! The real platform calls, on this computer. Nothing here sleeps the computer or changes a
//! power setting: one test holds an idle-sleep assertion (macOS) or power request (Windows)
//! for a moment, the other registers for sleep and wake notifications and stops again.
//!
//! Run them on a Mac or a Windows PC that is awake and signed in:
//! `cargo test -p cm-platform --test power -- --ignored --test-threads=1`.
//! On macOS the first test reads `pmset -g assertions` (read only) to see the assertion
//! appear under its reason and disappear again. On Windows `powercfg /requests` needs an
//! administrator, so the test only checks that holding and releasing succeed.

#[cfg(target_os = "macos")]
use cm_platform::power::AWAKE_REASON;
use cm_platform::power::{KeepAwake, PowerEvents};

#[cfg(target_os = "macos")]
fn assertions() -> String {
    let output = cm_platform::std_child_output(
        std::process::Command::new("/usr/bin/pmset").args(["-g", "assertions"]),
    )
    .expect("pmset runs");
    assert!(output.status.success(), "pmset -g assertions failed");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
#[ignore = "holds a real idle-sleep assertion for a moment"]
fn holds_one_system_assertion_until_the_last_guard_goes() {
    let awake = KeepAwake::new();
    let first = awake.hold().expect("the system keeps the computer awake");
    let second = awake.hold().expect("a second guard only counts");
    assert!(awake.is_keeping_awake());
    #[cfg(target_os = "macos")]
    assert_eq!(assertions().matches(AWAKE_REASON).count(), 1);
    drop(first);
    #[cfg(target_os = "macos")]
    assert_eq!(assertions().matches(AWAKE_REASON).count(), 1);
    drop(second);
    assert!(!awake.is_keeping_awake());
    #[cfg(target_os = "macos")]
    assert!(!assertions().contains(AWAKE_REASON));
}

#[test]
#[ignore = "registers for the system's real sleep and wake notifications"]
fn starts_and_stops_watching_sleep_and_wake() {
    for _ in 0..3 {
        let events = PowerEvents::start().expect("the system reports sleep and wake");
        drop(events);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let mut events = PowerEvents::start().expect("the system reports sleep and wake");
        let waited =
            tokio::time::timeout(std::time::Duration::from_millis(200), events.recv()).await;
        assert!(
            waited.is_err(),
            "nothing happens while the computer stays up"
        );
    });
}
