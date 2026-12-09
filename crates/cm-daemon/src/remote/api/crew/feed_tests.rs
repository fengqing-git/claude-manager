use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use cm_proto::{
    ApiError, CrewTask, ErrorCode, GiveCrewFolder, HostUsage, TeamJobEvents, TeamMemberRef,
    TeamsPauseState,
};
use cm_remote::api::CrewChoices;
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::sync::Notify;

use super::*;
use crate::crew::Crew;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::crew::SharedFolder;
use crate::remote::testing::crew as sample;

const SECOND: Duration = CREW_EVENT_INTERVAL;

/// The fixture's crew, readable or not.
struct Played {
    crew: Arc<Crew>,
    is_readable: AtomicBool,
    events: broadcast::Sender<Event>,
}

#[async_trait]
impl Crews for Played {
    fn crew(&self) -> Result<Arc<Crew>, ApiError> {
        if self.is_readable.load(Ordering::Relaxed) {
            return Ok(Arc::clone(&self.crew));
        }
        Err(ApiError::new(ErrorCode::Busy, "being read"))
    }

    fn home(&self) -> PathBuf {
        PathBuf::from(sample::HOME)
    }

    async fn shared_folders(&self) -> Result<Vec<SharedFolder>, ApiError> {
        Ok(Vec::new())
    }

    async fn give_folder(&self, _give: GiveCrewFolder) -> Result<(), ApiError> {
        Ok(())
    }

    async fn host_usage(&self) -> Result<HostUsage, ApiError> {
        Err(ApiError::internal("no computer"))
    }

    async fn choices(&self, _worker: &TeamMemberRef) -> Result<CrewChoices, ApiError> {
        Ok(CrewChoices::default())
    }

    fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    fn answered(&self) -> broadcast::Receiver<String> {
        broadcast::channel(1).1
    }
}

struct Following {
    fixture: Fixture,
    played: Arc<Played>,
    work: Work,
    feed: Feed,
}

async fn watching() -> Following {
    watching_a_crew(true).await
}

async fn watching_a_crew(is_readable: bool) -> Following {
    let fixture = fixture().await;
    let played = Arc::new(Played {
        crew: Arc::clone(&fixture.crew),
        is_readable: AtomicBool::new(is_readable),
        events: broadcast::channel(16).0,
    });
    let wake = Wake(Arc::new(Notify::new()));
    let mut work = Work::new(wake.clone());
    let crews = Arc::clone(&played) as Arc<dyn Crews>;
    let given = Arc::new(std::sync::Mutex::new(cm_remote::api::Granted::none()));
    let mut feed = Feed::start(&crews, &mut work, wake, given);
    feed.watch();
    Following {
        fixture,
        played,
        work,
        feed,
    }
}

fn task(id: &str, title: &str) -> Event {
    let mut task: CrewTask = sample::task(id, "working", "member");
    task.title = title.into();
    Event::CrewTask(Box::new(task))
}

fn goal(id: &str) -> Event {
    Event::CrewGoal(Box::new(sample::goal(id)))
}

impl Following {
    fn tell(&self, event: Event) {
        let heard = self.played.events.send(event);
        heard.expect("the feed listens");
    }

    async fn after(&mut self, wait: Duration) -> Vec<String> {
        tokio::time::sleep(wait).await;
        self.said(0)
    }

    fn said(&mut self, queued: usize) -> Vec<String> {
        let said = self.feed.take(queued);
        said.iter().map(name_of).collect()
    }
}

/// What a saying is of, in a word.
fn name_of(saying: &Sayings) -> String {
    match saying {
        Sayings::Task(batch) => format!("{} {}..{}", batch.task, batch.from, batch.to),
        Sayings::Change(change) => match change {
            CrewChange::Task { task } => format!("{} {}", task.id, task.title),
            CrewChange::Goal { goal } => goal.id.clone(),
            CrewChange::Worker { worker } => worker.name.clone(),
            CrewChange::WorkerRemoved { .. } => "a worker went".into(),
            CrewChange::ProjectRemoved { project } => format!("{project} went"),
            CrewChange::Pause { pause } => format!("paused {}", pause.is_paused),
            CrewChange::Reload => "reload".into(),
            other => format!("{other:?}"),
        },
    }
}

const A_MOMENT: Duration = Duration::from_millis(10);
const NOTHING: [&str; 0] = [];

#[tokio::test(start_paused = true)]
async fn each_thing_is_said_as_it_last_was_once_a_second() {
    let mut following = watching().await;
    following.tell(task("t00001", "one"));
    following.tell(goal("o00001"));
    assert_eq!(following.after(SECOND * 2).await, ["o00001", "t00001 one"]);
    following.tell(task("t00001", "two"));
    assert_eq!(
        following.after(A_MOMENT).await,
        ["t00001 two"],
        "after a quiet while, at once"
    );
    for title in ["three", "four"] {
        following.tell(task("t00001", title));
        assert_eq!(following.after(A_MOMENT).await, NOTHING);
    }
    assert_eq!(following.after(SECOND).await, ["t00001 four"]);
    assert_eq!(following.after(SECOND * 5).await, NOTHING);
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_lags_is_told_later_and_loses_nothing() {
    let mut following = watching().await;
    following.tell(task("t00001", "one"));
    following.tell(task("t00002", "one"));
    tokio::time::sleep(SECOND).await;
    assert_eq!(following.said(MAX_LAG_BYTES), NOTHING);
    following.tell(task("t00001", "two"));
    tokio::time::sleep(SECOND * 2).await;
    assert_eq!(following.said(MAX_LAG_BYTES), NOTHING);
    assert_eq!(following.said(0), ["t00001 two", "t00002 one"]);
}

#[tokio::test(start_paused = true)]
async fn what_is_said_while_an_overview_is_read_is_said_again_after_it() {
    let mut following = watching().await;
    following.feed.begin_overview();
    following.tell(task("t00001", "one"));
    assert_eq!(following.after(A_MOMENT).await, ["t00001 one"]);
    following.feed.end_overview();
    assert_eq!(
        following.said(0),
        ["t00001 one"],
        "the pages may show it older"
    );
    following.feed.end_overview();
    assert_eq!(following.said(0), NOTHING);
    // Pages nobody reads to their end are given up.
    following.feed.begin_overview();
    following.tell(task("t00001", "two"));
    tokio::time::sleep(OVERVIEW_READ * 2).await;
    assert_eq!(following.said(0), ["t00001 two"]);
    following.feed.end_overview();
    assert_eq!(following.said(0), NOTHING);
}

#[tokio::test(start_paused = true)]
async fn events_that_were_missed_have_the_phone_read_all_again() {
    let mut following = watching().await;
    for number in 0..40 {
        following.tell(task(&format!("t{number:05}"), "x"));
    }
    let said = following.after(SECOND * 2).await;
    assert_eq!(said[0], "reload");
    assert!(said.len() > 1, "and what came after it: {said:?}");
}

#[tokio::test(start_paused = true)]
async fn what_is_of_a_project_that_went_is_not_said_any_more() {
    let mut following = watching().await;
    following.tell(task("t00001", "one"));
    following.tell(Event::CrewProjectRemoved(
        serde_json::from_value(json!({ "id": "g1a2b3" })).expect("an id"),
    ));
    assert_eq!(following.after(SECOND * 2).await, ["g1a2b3 went"]);
}

#[tokio::test(start_paused = true)]
async fn workers_are_said_when_they_differ() {
    let mut following = watching().await;
    let ready = sample::worker("ready");
    following.tell(Event::CrewWorkers(vec![ready.clone()]));
    assert_eq!(following.after(SECOND).await, ["Work"]);
    following.tell(Event::CrewWorkers(vec![ready]));
    assert_eq!(following.after(SECOND).await, NOTHING);
    following.tell(Event::CrewWorkers(vec![sample::worker("resting")]));
    assert_eq!(following.after(SECOND).await, ["Work"]);
    following.tell(Event::CrewWorkers(Vec::new()));
    assert_eq!(following.after(SECOND).await, ["a worker went"]);
}

#[tokio::test(start_paused = true)]
async fn only_what_is_followed_is_said() {
    let mut following = watching().await;
    let batch = |task: &str| {
        Event::CrewTaskEvents(Box::new(TeamJobEvents {
            job: task.into(),
            events: Vec::new(),
            next: 7,
            input: cm_proto::TeamInput {
                is_live: true,
                can_continue: true,
            },
        }))
    };
    let open = following.fixture.start("Front").await;
    following.feed.follow(&open);
    following.tell(batch(&open));
    following.tell(batch("t99999"));
    assert_eq!(following.after(A_MOMENT).await, [format!("{open} 7..7")]);
    following.feed.unwatch();
    following.tell(task("t00001", "one"));
    following.tell(batch(&open));
    assert_eq!(following.after(SECOND).await, [format!("{open} 7..7")]);
    following.feed.keep_following(|_| false);
    following.tell(batch(&open));
    assert_eq!(following.after(SECOND).await, NOTHING);
    assert!(following.feed.is_idle());
}

#[tokio::test]
async fn a_followed_tasks_events_that_were_missed_are_to_be_fetched() {
    let mut following = watching().await;
    let crew = Arc::clone(&following.fixture.crew);
    let open = following.fixture.start("Front").await;
    following.feed.unwatch();
    following.feed.follow(&open);
    for _ in 0..40 {
        following.tell(Event::CrewPauseState(crew.pause_state()));
    }
    let next = crew
        .transcript(TeamTranscriptQuery {
            job: open.clone(),
            after: None,
            before: None,
            limit: None,
        })
        .await
        .expect("a transcript")
        .next;
    let told = format!("{open} {next}..{next}");
    let mut said = Vec::new();
    for _ in 0..100 {
        said.extend(following.after(A_MOMENT).await);
        if said.contains(&told) {
            break;
        }
    }
    assert_eq!(said, [told], "though nothing more comes of it");
}

#[tokio::test(start_paused = true)]
async fn the_last_of_a_task_that_closed_is_to_be_fetched() {
    let mut following = watching().await;
    following.feed.follow("t00009");
    following.tell(Event::CrewTaskEvents(Box::new(TeamJobEvents {
        job: "t00009".into(),
        events: Vec::new(),
        next: 12,
        input: cm_proto::TeamInput {
            is_live: false,
            can_continue: true,
        },
    })));
    assert_eq!(following.after(A_MOMENT).await, ["t00009 12..12"]);
}

#[tokio::test(start_paused = true)]
async fn too_many_batches_become_one_to_fetch() {
    let following = watching().await;
    let mut state = State::default();
    for number in 0..u64::try_from(MAX_BATCHES).expect("a count") + 1 {
        state.batch(CrewTaskEvents {
            task: "t00001".into(),
            events: Vec::new(),
            from: number,
            to: number + 1,
        });
    }
    let left: Vec<(u64, u64)> = state.batches.iter().map(|one| (one.from, one.to)).collect();
    let last = u64::try_from(MAX_BATCHES).expect("a count") + 1;
    assert_eq!(left, [(last, last)], "the gap says what to fetch");
    drop(following.work);
}

#[tokio::test(start_paused = true)]
async fn everything_paused_is_said() {
    let mut following = watching().await;
    let paused: TeamsPauseState = serde_json::from_value(json!({
        "paused": true, "since": sample::AT, "held": 1, "waiting": 0,
    }))
    .expect("a pause");
    following.tell(Event::CrewPauseState(paused));
    assert_eq!(following.after(SECOND).await, ["paused true"]);
}

#[tokio::test(start_paused = true)]
async fn a_crew_that_cannot_be_read_yet_is_said_once_it_can() {
    let mut following = watching_a_crew(false).await;
    following.tell(task("t00001", "one"));
    assert_eq!(following.after(LOOK_AGAIN * 3).await, NOTHING);
    following.played.is_readable.store(true, Ordering::Relaxed);
    assert_eq!(following.after(LOOK_AGAIN * 2).await, ["reload"]);
    following.tell(task("t00001", "two"));
    assert_eq!(following.after(SECOND).await, ["t00001 two"]);
    assert_eq!(following.after(LOOK_AGAIN * 3).await, NOTHING, "said once");
}
