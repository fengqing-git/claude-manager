//! The daemon stops only once the programs of the conversations it runs ended, as a Linux that
//! stops takes its programs with it: none is left running on the Mac, not even a `claude` that
//! ignores its terminal's hangup and has to be killed.

use std::path::Path;

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::json;

use crate::served::Served;

pub fn pid_in(file: &Path) -> Pid {
    let text = std::fs::read_to_string(file).unwrap();
    Pid::from_raw(text.trim().parse().unwrap())
}

/// Running, or ended without anyone collecting it.
pub fn is_left(pid: Pid) -> bool {
    kill(pid, None).is_ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemon_stops_once_the_programs_of_its_conversations_ended() {
    let served = Served::start().await;
    std::fs::write(served.run.ctl_file("claude-1.stubborn"), "").unwrap();
    let (host, started) = served.start_chat(json!({})).await;
    served.hello(&host, 1, &started.chat.session).await;
    let claude = pid_in(&served.run.ctl_file("claude-1.pid"));
    let bridge = pid_in(&served.run.bridge(&host).join("pid"));
    assert!(is_left(claude) && is_left(bridge));

    served.stop().await;
    let left: Vec<Pid> = [claude, bridge]
        .into_iter()
        .filter(|pid| is_left(*pid))
        .collect();
    // The test's own children: whatever is left ends here, so that its runtime can end too.
    for pid in &left {
        let _ = kill(*pid, Signal::SIGKILL);
    }
    assert!(
        left.is_empty(),
        "still running once the daemon stopped: {left:?} (claude {claude}, bridge {bridge})"
    );
}
