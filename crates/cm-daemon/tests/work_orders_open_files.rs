//! This Mac running short of files it can have open at once (`docs/delegation.md`〈這台 Mac
//! 開啟的檔案〉), with readings the test sets: from 85 % Codex on this computer starts nothing
//! new while the accounts go on, the person hears once per peak, under 80 % the waiting tasks
//! start by themselves, and a bug report carries the readings and who held the most.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! work_orders_open_files` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::path::Path;
use std::time::Duration;

use cm_proto::{
    Event, FeedbackItemKind, FeedbackTarget, Notice, NoticeCode, PrepareFeedback, TeamJob,
    TeamJobState, TeamWaitReason, method,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use work_orders_support::{Factory, Setup, session, task};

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
async fn fill(factory: &Factory, percent: u64) {
    let open = (LIMIT * percent).div_ceil(100);
    assert!(
        cm_daemon::testing::set_open_files(
            factory.daemon().paths.data_dir(),
            open,
            LIMIT,
            &PROGRAMS
        )
        .await,
        "the daemon is registered"
    );
}

/// The `open_files_low` notices the daemon sends to every client.
struct Notices(mpsc::UnboundedReceiver<Notice>);

impl Notices {
    async fn follow(factory: &Factory) -> Self {
        let client = factory.daemon().client().await;
        let mut events = client.subscribe(None).await.unwrap();
        let (sender, receiver) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let _client = client;
            while let Some(event) = events.next_event().await {
                if let Event::Notice(notice) = event
                    && notice.code == NoticeCode::OpenFilesLow
                    && sender.send(notice).is_err()
                {
                    return;
                }
            }
        });
        Self(receiver)
    }

    async fn next(&mut self) -> Notice {
        tokio::time::timeout(Duration::from_secs(10), self.0.recv())
            .await
            .expect("the person is told")
            .unwrap()
    }

    /// Whether none comes within a moment.
    async fn is_quiet(&mut self) -> bool {
        tokio::time::timeout(Duration::from_millis(500), self.0.recv())
            .await
            .is_err()
    }
}

fn reason(job: &TeamJob) -> Option<TeamWaitReason> {
    job.waiting.as_ref().map(|waiting| waiting.reason)
}

async fn until_reason(factory: &Factory, id: &str, wanted: TeamWaitReason) -> TeamJob {
    factory
        .until(id, &format!("waiting for {wanted:?}"), |job| {
            reason(job) == Some(wanted)
        })
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_waits_while_this_mac_is_short_of_files_and_goes_on_by_itself() {
    // Room on Codex for every task it gets: only the hold keeps them waiting.
    let mut factory = Factory::start(Setup {
        alpha: Some(1),
        beta: Some(1),
        codex: 3,
        ..Setup::default()
    })
    .await;
    let mut notices = Notices::follow(&factory).await;
    let codex = json!({"kinds": ["codex"]});

    // Codex works on one task before the Mac fills up.
    let before = factory
        .create(json!([task("before", "normal", codex.clone(), &[])]))
        .await
        .remove(0)
        .id;
    let mut before_run = factory.workers.take_job(&before).await;
    let conversation = session();
    before_run.start(&conversation);
    factory
        .until(&before, "a conversation", |job| job.session.is_some())
        .await;

    fill(&factory, 87).await;
    let notice = notices.next().await;
    assert_eq!(notice.instance, None);
    assert_eq!(notice.params.get("percent").map(String::as_str), Some("87"));
    assert_eq!(
        notice.params.get("programs").map(String::as_str),
        Some("codex\nnode\nGoogle Chrome")
    );
    assert_eq!(
        notice.params.get("resumeBelow").map(String::as_str),
        Some("80")
    );
    assert!(before_run.is_alive(), "what already runs goes on");
    assert_eq!(factory.job(&before).await.state, TeamJobState::Working);

    // A task only Codex may take waits and says why; one for an account starts there.
    let created = factory
        .create(json!([
            task("held", "normal", codex.clone(), &[]),
            task("on-alpha", "normal", factory.only(&[factory.alpha]), &[]),
        ]))
        .await;
    let (held, on_alpha) = (created[0].id.clone(), created[1].id.clone());
    until_reason(&factory, &held, TeamWaitReason::OpenFilesLimit).await;
    let _alpha_run = factory.workers.take_job(&on_alpha).await;
    assert_eq!(factory.job(&on_alpha).await.helper, Some(factory.alpha));
    let (listed, is_error) = factory.main_tool(None, "list_tasks", json!({})).await;
    assert!(!is_error, "{listed}");
    assert!(
        listed
            .to_string()
            .contains("this Mac is close to its limit of open files"),
        "the main account's Claude reads why: {listed}"
    );

    // A follow-up to Codex's finished task waits in the queue instead of starting it.
    before_run.report(&conversation, "## Done\nDone.");
    factory.until_state(&before, TeamJobState::Review).await;
    let replied = factory
        .ok(
            "team.reply",
            json!({"job": before, "message": "One more thing."}),
        )
        .await;
    assert_eq!(replied["state"], "queued", "{replied:#}");
    until_reason(&factory, &before, TeamWaitReason::OpenFilesLimit).await;

    // Between 80 % and 85 % agents stay held, and nobody is told again.
    fill(&factory, 82).await;
    assert!(
        !factory
            .workers
            .starts_within(&held, Duration::from_secs(1))
            .await
    );
    assert!(
        !factory
            .workers
            .starts_within(&before, Duration::from_millis(200))
            .await
    );
    assert_eq!(
        reason(&factory.job(&held).await),
        Some(TeamWaitReason::OpenFilesLimit)
    );
    assert!(notices.is_quiet().await);

    // Under 80 % both start by themselves; the follow-up goes on in the same conversation.
    fill(&factory, 79).await;
    let _held_run = factory.workers.take_job(&held).await;
    let again = factory.workers.take_job(&before).await;
    assert_eq!(again.resumed(), Some(conversation.as_str()));
    again.heard("One more thing.").await;
    factory.until_state(&held, TeamJobState::Working).await;
    assert_eq!(reason(&factory.job(&held).await), None);

    // Back over 85 % within the same peak: held again, but told only once.
    fill(&factory, 90).await;
    let later = factory
        .create(json!([task("later", "normal", codex.clone(), &[])]))
        .await
        .remove(0)
        .id;
    until_reason(&factory, &later, TeamWaitReason::OpenFilesLimit).await;
    assert!(notices.is_quiet().await, "the same peak is told once");

    // Under 65 % the peak is over; the next one is told again.
    fill(&factory, 60).await;
    let _later_run = factory.workers.take_job(&later).await;
    fill(&factory, 88).await;
    assert_eq!(
        notices
            .next()
            .await
            .params
            .get("percent")
            .map(String::as_str),
        Some("88")
    );

    // A bug report carries the readings and who held the most at the fullest.
    let draft = factory
        .client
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
    assert_eq!(report["agentsHeld"], true);
    assert_eq!(
        (
            &report["warnPercent"],
            &report["holdPercent"],
            &report["resumeBelowPercent"]
        ),
        (&json!(70), &json!(85), &json!(80))
    );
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
    let recent = report["recent"].as_array().unwrap();
    let set: Vec<u64> = recent
        .iter()
        .filter(|reading| reading["at"].is_string() && reading["limit"] == LIMIT)
        .map(|reading| reading["open"].as_u64().unwrap() * 100 / LIMIT)
        .collect();
    assert!(set.ends_with(&[87, 82, 79, 90, 60, 88]), "{report:#}");
    assert!(!text.contains('/'), "no paths: {text}");
    factory
        .client
        .call::<method::FeedbackDiscard>(FeedbackTarget { draft: draft.id })
        .await
        .unwrap();

    fill(&factory, 10).await;
    factory.stop().await;
}
