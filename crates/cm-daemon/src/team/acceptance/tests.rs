//! Background reviews end to end: tasks a scripted helper finishes, and the main account's
//! conversation resumed by a scripted host the test plays.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use cm_model::InstanceId;
use cm_proto::{
    Event, ExitStatus, NoticeCode, Signal, TeamAcceptance, TeamAcceptanceReason,
    TeamAcceptanceState, TeamJobItem, TeamJobState, TeamTranscriptQuery,
};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::host::{Host, Place};
use super::plan::Timing;
use crate::runtime::{SessionInput, SessionOutput};
use crate::team::Team;
use crate::team::linux::Process;
use crate::team::tests::{Fixture, fixture, result};

const CONVERSATION: &str = "0b5c7d2e-3333-4a5b-9c3d-00000000000a";
const PATIENCE: Duration = Duration::from_secs(10);

/// The main account's conversation resumed for a review, for the test to play.
struct Review {
    account: InstanceId,
    args: Vec<String>,
    cwd: PathBuf,
    input: mpsc::Receiver<SessionInput>,
    output: mpsc::Sender<SessionOutput>,
    ending: Option<oneshot::Sender<NoticeCode>>,
}

impl Review {
    /// What was written to stdin before it ended.
    async fn prompt(&mut self) -> String {
        let mut bytes = Vec::new();
        while let Some(input) = self.input.recv().await {
            match input {
                SessionInput::Data(data) => bytes.extend_from_slice(&data),
                SessionInput::Eof => break,
                _ => {}
            }
        }
        String::from_utf8(bytes).unwrap()
    }

    async fn say(&self, line: Value) {
        let text = format!("{line}\n");
        self.output
            .send(SessionOutput::Stdout(Bytes::from(text)))
            .await
            .unwrap();
    }

    async fn complain(&self, text: &str) {
        self.output
            .send(SessionOutput::Stderr(Bytes::from(text.to_owned())))
            .await
            .unwrap();
    }

    async fn exit(&self, code: i32) {
        let _ = self
            .output
            .send(SessionOutput::Exit(ExitStatus::Code(code)))
            .await;
    }

    async fn signal(&mut self) -> Option<Signal> {
        while let Some(input) = self.input.recv().await {
            if let SessionInput::Signal(signal) = input {
                return Some(signal);
            }
        }
        None
    }

    async fn init(&self) {
        self.say(json!({"type": "system", "subtype": "init", "session_id": CONVERSATION}))
            .await;
    }
}

struct FakeHost {
    is_ready: Mutex<bool>,
    is_desktop_open: Mutex<bool>,
    open: Mutex<Result<Option<Place>, String>>,
    reviews: mpsc::UnboundedSender<Review>,
}

impl Host for FakeHost {
    fn is_ready(&self, _account: InstanceId) -> bool {
        *self.is_ready.lock().unwrap()
    }

    fn is_desktop_open(&self, _account: InstanceId) -> bool {
        *self.is_desktop_open.lock().unwrap()
    }

    fn open_in(&self, _conversation: String) -> BoxFuture<'static, Result<Option<Place>, String>> {
        let open = self.open.lock().unwrap().clone();
        Box::pin(async move { open })
    }

    fn resume(
        &self,
        account: InstanceId,
        args: Vec<String>,
        cwd: PathBuf,
        _origin: String,
    ) -> BoxFuture<'static, Result<Process, String>> {
        let (input, inputs) = mpsc::channel(64);
        let (outputs, output) = mpsc::channel(64);
        let (ending_sender, ending) = oneshot::channel();
        let _ = self.reviews.send(Review {
            account,
            args,
            cwd,
            input: inputs,
            output: outputs,
            ending: Some(ending_sender),
        });
        Box::pin(async move {
            Ok(Process {
                input,
                output,
                ending: Some(ending),
                terminate: CancellationToken::new(),
                _keep: Box::new(()),
            })
        })
    }
}

struct Reviews {
    host: Arc<FakeHost>,
    started: mpsc::UnboundedReceiver<Review>,
}

impl Reviews {
    async fn next(&mut self) -> Review {
        tokio::time::timeout(PATIENCE, self.started.recv())
            .await
            .expect("a review starts")
            .unwrap()
    }

    /// Nothing starts for a while.
    async fn none(&mut self) {
        let started = tokio::time::timeout(Duration::from_millis(400), self.started.recv()).await;
        assert!(started.is_err(), "no review starts");
    }
}

/// Follows news with short waits; routine reviews are not batched.
async fn follow(fixture: &Fixture) -> Reviews {
    let main = fixture.main;
    fixture
        .store
        .call(move |store| {
            store.set_team_review_policy(
                main,
                &cm_store::TeamReviewPolicyRecord {
                    digest_minutes: 0,
                    ..cm_store::TeamReviewPolicyRecord::default()
                },
            )
        })
        .await
        .unwrap();
    let team = &fixture.team;
    team.set_review_timing(Timing {
        settle: Duration::from_millis(30),
        max_settle: Duration::from_millis(300),
    });
    let (reviews, started) = mpsc::unbounded_channel();
    let host = Arc::new(FakeHost {
        is_ready: Mutex::new(true),
        is_desktop_open: Mutex::new(false),
        open: Mutex::new(Ok(None)),
        reviews,
    });
    team.start_reviews(Arc::clone(&host) as Arc<dyn Host>);
    Reviews { host, started }
}

/// Hands Lucky a task in the conversation and lets it finish.
async fn finished(fixture: &mut Fixture, title: &str) -> String {
    finished_from(fixture, title, false).await
}

/// The same, handed out from Claude Desktop's Code tab when `from_desktop`.
async fn finished_from(fixture: &mut Fixture, title: &str, from_desktop: bool) -> String {
    let (job, claude) = fixture.started(json!({"title": title})).await;
    fixture
        .team
        .adopt(&job, fixture.main, CONVERSATION)
        .await
        .unwrap();
    if from_desktop {
        fixture
            .team
            .change(&job, true, |entry| entry.job.from_desktop = true)
            .await;
    }
    claude
        .say(result(&format!("## What I did\n{title}"), false))
        .await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| {
            matches!(job.state, TeamJobState::Done | TeamJobState::Review)
        })
        .await;
    // A run that reports leaves its task waiting for review (待驗收).
    fixture
        .team
        .change(&job, true, |entry| entry.job.state = TeamJobState::Review)
        .await;
    fixture.team.wake_reviews();
    job
}

async fn until_status(team: &Team, reached: impl Fn(&TeamAcceptance) -> bool) -> TeamAcceptance {
    for _ in 0..500 {
        if let Some(status) = team
            .acceptances()
            .into_iter()
            .find(|status| status.conversation == CONVERSATION)
            .filter(|status| reached(status))
        {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the review did not get there: {:?}", team.acceptances());
}

async fn until_waiting(team: &Team, count: usize) {
    for _ in 0..500 {
        if team.notifications().await.len() == count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{} notifications wait", team.notifications().await.len());
}

/// Clients are told the conversation's hold cleared, and it is no longer listed.
async fn until_cleared(team: &Team, events: &mut broadcast::Receiver<cm_proto::Event>) {
    let cleared = tokio::time::timeout(PATIENCE, async {
        loop {
            match events.recv().await {
                Ok(cm_proto::Event::TeamAcceptance(told))
                    if told.state == TeamAcceptanceState::Cleared =>
                {
                    return *told;
                }
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => panic!("the events ended"),
            }
        }
    })
    .await
    .expect("a cleared hold is told");
    assert_eq!(cleared.conversation, CONVERSATION);
    assert!(
        team.acceptances()
            .iter()
            .all(|status| status.state != TeamAcceptanceState::Held),
        "no longer listed as held"
    );
}

async fn notices(team: &Team, job: &str) -> Vec<String> {
    team.transcript(TeamTranscriptQuery {
        job: job.to_owned(),
        after: None,
        before: None,
        limit: None,
    })
    .await
    .unwrap()
    .events
    .into_iter()
    .filter_map(|event| match event.item {
        TeamJobItem::Notice { text, .. } => Some(text),
        _ => None,
    })
    .collect()
}

#[tokio::test]
async fn a_finished_task_is_reviewed_in_its_conversation_when_nobody_has_it_open() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    let job = finished(&mut fixture, "Fix login").await;
    let mut review = reviews.next().await;
    assert_eq!(review.account, fixture.main);
    assert_eq!(
        review.cwd,
        fixture.repo.join("src"),
        "where the conversation handed it out"
    );
    assert_eq!(review.args[..3], ["-p", "--resume", CONVERSATION]);
    let prompt = review.prompt().await;
    assert!(prompt.starts_with("[Collaboration update]\n\n"), "{prompt}");
    assert!(
        prompt.contains(&format!(
            "Task {job} \"Fix login\" — Lucky finished. Its report begins:\nSent "
        )),
        "{prompt}"
    );
    assert!(
        prompt.contains(&format!(
            "(UTC), less than a minute before this update.\n> ## What I did\n> Fix login\nBranch: cm/lucky/{job}"
        )),
        "{prompt}"
    );
    assert!(prompt.contains("Nobody is at the keyboard"), "{prompt}");
    assert_eq!(fixture.team.reviewing(CONVERSATION), Some(fixture.main));
    assert!(fixture.team.job(&job).unwrap().reviewing, "驗收中");
    assert_eq!(
        fixture.team.notifications().await.len(),
        1,
        "until Claude Code has it"
    );

    review.init().await;
    until_waiting(&fixture.team, 0).await;
    review
        .say(json!({"type": "result", "subtype": "success", "is_error": false,
            "result": "Accepted it.", "duration_ms": 61000,
            "usage": {"input_tokens": 1200, "cache_read_input_tokens": 47010, "output_tokens": 2113}}))
        .await;
    review.exit(0).await;
    let status = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Done
    })
    .await;
    assert_eq!(status.jobs, std::slice::from_ref(&job));
    assert_eq!(status.leader, fixture.main);
    assert!(status.started_at.is_some() && status.ended_at.is_some());
    assert_eq!(fixture.team.reviewing(CONVERSATION), None);
    assert!(!fixture.team.job(&job).unwrap().reviewing);
    let notices = notices(&fixture.team, &job).await;
    assert!(
        notices.iter().any(|notice| notice
            .starts_with("Main's conversation reviewed this in the background: ")
            && notice.ends_with("48,210 input and 2,113 output tokens.")),
        "{notices:?}"
    );
    reviews.none().await;
}

#[tokio::test]
async fn a_conversation_a_window_shows_is_left_to_the_app() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    fixture
        .team
        .watch("window-1".to_owned(), vec![CONVERSATION.to_owned()])
        .unwrap();
    finished(&mut fixture, "Fix login").await;
    reviews.none().await;
    assert_eq!(fixture.team.notifications().await.len(), 1);
    assert!(fixture.team.acceptances().is_empty());
    fixture
        .team
        .watch("window-1".to_owned(), Vec::new())
        .unwrap();
    fixture.team.wake_reviews();
    let review = reviews.next().await;
    assert_eq!(review.account, fixture.main);
}

#[tokio::test]
async fn the_main_account_must_run_and_is_never_started_for_it() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    *reviews.host.is_ready.lock().unwrap() = false;
    let first = finished(&mut fixture, "Fix login").await;
    let held = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Held
    })
    .await;
    assert_eq!(
        held.note.as_deref(),
        Some("Waiting for the main account to start.")
    );
    assert_eq!(held.jobs, std::slice::from_ref(&first));
    let second = finished(&mut fixture, "Fix logout").await;
    reviews.none().await;
    *reviews.host.is_ready.lock().unwrap() = true;
    fixture
        .events
        .publish(Event::TeamChanged(cm_proto::TeamSettings {
            instance: fixture.main,
            enabled: true,
            helpers: Vec::new(),
            agents: Vec::new(),
            factory_running: true,
        }));
    let mut review = reviews.next().await;
    let prompt = review.prompt().await;
    assert!(
        prompt.contains(&format!("Task {first} ")) && prompt.contains(&format!("Task {second} ")),
        "tasks that finished meanwhile go together: {prompt}"
    );
    until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Running
    })
    .await;
}

#[tokio::test]
async fn a_conversation_open_elsewhere_waits_for_whoever_has_it() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    *reviews.host.open.lock().unwrap() = Ok(Some(Place::Account(fixture.main)));
    finished(&mut fixture, "Fix login").await;
    let held = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Held
    })
    .await;
    assert!(held.note.unwrap().contains("open elsewhere"));
    reviews.none().await;
    assert_eq!(fixture.team.notifications().await.len(), 1);

    // Closed there, the next look starts the review and clients drop the hold.
    let mut events = fixture.events.subscribe();
    *reviews.host.open.lock().unwrap() = Ok(None);
    if let Some(known) = fixture
        .team
        .acceptance()
        .conversations
        .get_mut(CONVERSATION)
    {
        known.memory.retry_at = None;
    }
    fixture.team.wake_reviews();
    reviews.next().await;
    until_cleared(&fixture.team, &mut events).await;
}

#[tokio::test]
async fn one_review_runs_per_conversation_and_what_finishes_meanwhile_goes_next() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    let first = finished(&mut fixture, "Fix login").await;
    let mut review = reviews.next().await;
    review.prompt().await;
    review.init().await;
    until_waiting(&fixture.team, 0).await;
    let second = finished(&mut fixture, "Fix logout").await;
    reviews.none().await;
    review.say(result("Accepted it.", false)).await;
    review.exit(0).await;
    let mut next = reviews.next().await;
    let prompt = next.prompt().await;
    assert!(prompt.contains(&format!("Task {second} ")), "{prompt}");
    assert!(!prompt.contains(&format!("Task {first} ")), "{prompt}");
}

#[tokio::test]
async fn a_conversation_the_main_account_no_longer_has_keeps_its_news() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    finished(&mut fixture, "Fix login").await;
    let mut review = reviews.next().await;
    review.prompt().await;
    // What Claude Code 2.1.327 prints for a conversation it lacks.
    review
        .say(
            json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
            "num_turns": 0, "session_id": CONVERSATION}),
        )
        .await;
    review
        .complain(&format!(
            "No conversation found with session ID: {CONVERSATION}\n"
        ))
        .await;
    review.exit(1).await;
    let status = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Failed
    })
    .await;
    assert_eq!(
        status.note.as_deref(),
        Some("Main's Claude Code no longer has this conversation.")
    );
    assert_eq!(fixture.team.notifications().await.len(), 1);
    reviews.none().await;
}

#[tokio::test]
async fn a_review_that_fails_after_taking_the_news_puts_it_back() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    let job = finished(&mut fixture, "Fix login").await;
    let mut review = reviews.next().await;
    review.prompt().await;
    review.init().await;
    until_waiting(&fixture.team, 0).await;
    review
        .say(result("API Error: 500 Internal server error", true))
        .await;
    review.exit(1).await;
    let status = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Failed
    })
    .await;
    assert!(status.note.unwrap().contains("API Error: 500"));
    until_waiting(&fixture.team, 1).await;
    assert_eq!(fixture.team.notifications().await[0].job, job);
    let notices = notices(&fixture.team, &job).await;
    assert!(
        notices
            .iter()
            .any(|notice| notice.contains("background review stopped early")),
        "{notices:?}"
    );
    reviews.none().await;
}

#[tokio::test]
async fn opening_the_conversation_hands_a_running_review_over() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    finished(&mut fixture, "Fix login").await;
    let mut review = reviews.next().await;
    review.prompt().await;
    review.init().await;
    fixture
        .team
        .watch("window-1".to_owned(), vec![CONVERSATION.to_owned()])
        .unwrap();
    fixture.team.wake_reviews();
    assert_eq!(review.signal().await, Some(Signal::Int));
    review.exit(130).await;
    let status = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Done && status.note.is_some()
    })
    .await;
    assert!(status.note.unwrap().contains("opened"));
    assert_eq!(fixture.team.notifications().await.len(), 0);
}

#[tokio::test]
async fn the_account_stopping_under_a_review_is_a_failure_tried_again() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    finished(&mut fixture, "Fix login").await;
    let mut review = reviews.next().await;
    review.prompt().await;
    review.init().await;
    until_waiting(&fixture.team, 0).await;
    let _ = review
        .ending
        .take()
        .unwrap()
        .send(NoticeCode::InstanceStopping);
    review.exit(255).await;
    let status = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Failed
    })
    .await;
    assert_eq!(
        status.note.as_deref(),
        Some("Main's sandbox stopped during the review.")
    );
    until_waiting(&fixture.team, 1).await;
}

#[tokio::test]
async fn the_daemon_stopping_stops_a_review_and_keeps_its_news() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    finished(&mut fixture, "Fix login").await;
    let mut review = reviews.next().await;
    review.prompt().await;
    review.init().await;
    until_waiting(&fixture.team, 0).await;
    fixture.events.publish(Event::DaemonStopping);
    assert_eq!(review.signal().await, Some(Signal::Int));
    review.exit(130).await;
    let status = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Failed
    })
    .await;
    assert!(status.note.unwrap().contains("Claude Manager stopped"));
    until_waiting(&fixture.team, 1).await;
}

#[tokio::test]
async fn a_paused_factory_reviews_nothing_until_it_runs_again() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    let main = fixture.main;
    // Paused while the task runs: a paused factory starts no task either.
    let (job, claude) = fixture.started(json!({"title": "Fix login"})).await;
    fixture
        .team
        .adopt(&job, fixture.main, CONVERSATION)
        .await
        .unwrap();
    fixture
        .store
        .call(move |store| store.set_team_factory(main, false))
        .await
        .unwrap();
    claude.say(result("## What I did\nFix login", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    fixture.team.wake_reviews();
    let held = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Held
    })
    .await;
    assert_eq!(held.note.as_deref(), Some("The factory is paused."));
    reviews.none().await;
    let mut events = fixture.events.subscribe();
    fixture
        .store
        .call(move |store| store.set_team_factory(main, true))
        .await
        .unwrap();
    fixture.team.wake_reviews();
    reviews.next().await;
    // Clients hear that the hold cleared, without asking.
    until_cleared(&fixture.team, &mut events).await;
}

#[tokio::test]
async fn a_conversation_in_claude_desktop_is_reviewed_only_once_claude_desktop_closes() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    *reviews.host.is_desktop_open.lock().unwrap() = true;
    let job = finished_from(&mut fixture, "Fix login", true).await;
    let held = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Held
    })
    .await;
    assert_eq!(
        held.reason,
        Some(TeamAcceptanceReason::ConversationInDesktop)
    );
    assert_eq!(held.jobs, std::slice::from_ref(&job));
    reviews.none().await;
    assert_eq!(
        fixture.team.notifications().await.len(),
        1,
        "its news waits"
    );

    // Closed: nothing can write beside a review now.
    *reviews.host.is_desktop_open.lock().unwrap() = false;
    fixture.team.wake_reviews();
    let mut review = reviews.next().await;
    assert!(review.prompt().await.contains(&format!("Task {job} ")));
    review.init().await;
    until_waiting(&fixture.team, 0).await;

    // Opening Claude Desktop again stops the review at once, as a window opening it does.
    *reviews.host.is_desktop_open.lock().unwrap() = true;
    fixture.team.desktop_opening(fixture.main);
    assert_eq!(review.signal().await, Some(Signal::Int));
    review.exit(130).await;
    let status = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Done && status.note.is_some()
    })
    .await;
    assert!(status.note.unwrap().contains("opened"));
    assert_eq!(
        fixture.team.notifications().await.len(),
        0,
        "the conversation has the news it took"
    );
}

#[tokio::test]
async fn claude_desktop_opening_leaves_other_reviews_alone() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    finished(&mut fixture, "Fix login").await;
    let mut review = reviews.next().await;
    review.prompt().await;
    review.init().await;
    *reviews.host.is_desktop_open.lock().unwrap() = true;
    fixture.team.desktop_opening(fixture.main);
    let signal = tokio::time::timeout(Duration::from_millis(400), review.signal()).await;
    assert!(
        signal.is_err(),
        "a terminal's conversation goes on: {signal:?}"
    );
    review.say(result("Accepted it.", false)).await;
    review.exit(0).await;
}

#[tokio::test]
async fn a_conversation_claude_desktops_code_tab_holds_waits_for_it() {
    let mut fixture = fixture().await;
    let mut reviews = follow(&fixture).await;
    let main = fixture.main;
    *reviews.host.open.lock().unwrap() = Ok(Some(Place::Desktop(main)));
    finished(&mut fixture, "Fix login").await;
    let held = until_status(&fixture.team, |status| {
        status.state == TeamAcceptanceState::Held
    })
    .await;
    assert_eq!(
        held.reason,
        Some(TeamAcceptanceReason::ConversationInDesktop)
    );
    reviews.none().await;
}
