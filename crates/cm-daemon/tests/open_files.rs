//! This Mac running short of files it can have open at once, with readings the test sets: the
//! person hears once per peak, and a bug report carries the readings and who held the most.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::time::Duration;

use cm_client::EventStream;
use cm_proto::{
    Event, FeedbackItemKind, FeedbackTarget, Notice, NoticeCode, PrepareFeedback, method,
};
use common::TestDaemon;
use serde_json::{Value, json};

const LIMIT: u64 = 122_880;
/// The programs holding the most, the busiest first: one more than a report names.
const PROGRAMS: [(&str, u32, u64); 6] = [
    ("codex", 812, 2400),
    ("codex", 813, 2300),
    ("node", 90, 1300),
    ("Google Chrome", 77, 900),
    ("zsh", 5, 30),
    ("login", 3, 10),
];

/// Makes the daemon read `percent` of the limit as this Mac's open files, and read once.
async fn fill(daemon: &TestDaemon, percent: u64) {
    let open = (LIMIT * percent).div_ceil(100);
    assert!(
        cm_daemon::testing::set_open_files(daemon.paths.data_dir(), open, LIMIT, &PROGRAMS).await,
        "the daemon is registered"
    );
}

/// The next `open_files_low` notice within a moment.
async fn told(events: &mut EventStream) -> Option<Notice> {
    tokio::time::timeout(Duration::from_secs(1), async {
        while let Some(event) = events.next_event().await {
            if let Event::Notice(notice) = event
                && notice.code == NoticeCode::OpenFilesLow
            {
                return notice;
            }
        }
        panic!("the daemon went away");
    })
    .await
    .ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_person_hears_once_per_peak_and_a_report_carries_the_readings() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let listener = daemon.client().await;
    let mut events = listener.subscribe(None).await.unwrap();

    fill(&daemon, 84).await;
    assert_eq!(told(&mut events).await, None);
    fill(&daemon, 87).await;
    let notice = told(&mut events).await.expect("the person is told");
    assert_eq!(notice.instance, None);
    let param = |key: &str| notice.params.get(key).map(String::as_str);
    assert_eq!(param("percent"), Some("87"));
    assert_eq!(param("programs"), Some("codex\nnode\nGoogle Chrome"));
    assert_eq!(param("resumeBelow"), Some("80"));
    fill(&daemon, 79).await;
    fill(&daemon, 90).await;
    assert_eq!(told(&mut events).await, None, "the same peak is told once");
    // Under 65 % the peak is over; the next one is told again.
    fill(&daemon, 60).await;
    fill(&daemon, 88).await;
    let again = told(&mut events).await.expect("told again");
    assert_eq!(again.params.get("percent").map(String::as_str), Some("88"));

    let draft = client
        .call::<method::FeedbackPrepare>(PrepareFeedback {
            summary: "Claude Manager\n".into(),
        })
        .await
        .unwrap();
    let item = draft
        .items
        .iter()
        .find(|item| item.name == "system-files.json")
        .expect("the report carries this Mac's open files");
    assert_eq!(item.kind, FeedbackItemKind::SystemFiles);
    let text = std::fs::read_to_string(Path::new(&draft.folder).join("system-files.json")).unwrap();
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (
            &report["warnPercent"],
            &report["holdPercent"],
            &report["resumeBelowPercent"]
        ),
        (&json!(70), &json!(85), &json!(80))
    );
    assert_eq!(report["agentsHeld"], true);
    assert_eq!(report["peak"]["percent"], 90, "{report:#}");
    assert_eq!(report["peak"]["limit"], LIMIT);
    let names: Vec<(&str, u64)> = report["peak"]["programs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|program| {
            (
                program["name"].as_str().unwrap(),
                program["pid"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("codex", 812),
            ("codex", 813),
            ("node", 90),
            ("Google Chrome", 77),
            ("zsh", 5)
        ],
        "the five holding the most"
    );
    assert_eq!(report["now"]["percent"], 88);
    // Besides the readings set here, the daemon read this Mac itself as it started.
    let set: Vec<u64> = report["recent"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|reading| reading["at"].is_string() && reading["limit"] == LIMIT)
        .map(|reading| reading["open"].as_u64().unwrap() * 100 / LIMIT)
        .collect();
    assert!(set.ends_with(&[84, 87, 79, 90, 60, 88]), "{report:#}");
    assert!(!text.contains('/'), "no paths: {text}");
    client
        .call::<method::FeedbackDiscard>(FeedbackTarget { draft: draft.id })
        .await
        .unwrap();
    daemon.stop().await;
}
