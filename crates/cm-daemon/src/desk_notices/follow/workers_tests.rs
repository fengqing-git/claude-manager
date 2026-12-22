use cm_proto::DeskNotices;

use super::super::testing::{Watched, last_left, only};
use super::*;
use crate::desk_notices::samples::{PROJECT, instance, project, worker};

const SECOND: Duration = Duration::from_secs(1);
/// By then a card that stands shows.
const SHOWN: Duration = Duration::from_secs(6);

/// The one account of [`project`], which could work before.
struct Kit {
    watched: Watched,
    workers: Follower,
}

impl Kit {
    fn new() -> Self {
        let watched = Watched::new();
        let workers = Follower::new(Arc::clone(&watched.window));
        let mut kit = Self { watched, workers };
        kit.works();
        kit
    }

    fn is_told(&mut self, workers: Vec<CrewWorker>, down: &HashSet<TeamMemberRef>) {
        self.workers.told(workers);
        self.workers.look(&[project()], down);
    }

    fn works(&mut self) {
        self.is_told(vec![worker("ready", None)], &HashSet::new());
    }

    fn cannot(&mut self, problem: &str) {
        let down = HashSet::from([account()]);
        self.is_told(vec![worker("unavailable", Some(problem))], &down);
    }

    /// `crew.workers` has it work, and no more than a check says so.
    fn tries_again(&mut self) {
        let down = HashSet::from([account()]);
        self.is_told(vec![worker("working", None)], &down);
    }

    /// Whoever follows them looks when they say to.
    async fn after(&mut self, time: Duration) -> DeskNotices {
        let until = Instant::now() + time;
        while let Some(at) = self.workers.next_look().filter(|at| *at <= until) {
            tokio::time::sleep_until(at).await;
            let down = HashSet::from([account()]);
            self.workers.look(&[project()], &down);
        }
        tokio::time::sleep_until(until).await;
        self.watched.now().await
    }

    fn put_away(&self, list: &DeskNotices) {
        let ids = std::slice::from_ref(&only(list).id);
        self.watched.window.dismiss(ids);
    }
}

fn account() -> TeamMemberRef {
    TeamMemberRef::Account(instance())
}

#[tokio::test(start_paused = true)]
async fn a_try_that_comes_to_nothing_tells_nothing() {
    let mut kit = Kit::new();
    kit.cannot("version_not_allowed");
    let first = kit.after(SHOWN).await;
    kit.tries_again();
    assert_eq!(kit.after(SECOND * 60).await.notices, first.notices);
    kit.cannot("version_not_allowed");
    let list = kit.after(SHOWN).await;
    assert_eq!(list.revision, first.revision);
}

#[tokio::test(start_paused = true)]
async fn put_away_it_stays_so_through_its_tries() {
    let mut kit = Kit::new();
    kit.cannot("version_not_allowed");
    let list = kit.after(SHOWN).await;
    kit.put_away(&list);
    for _ in 0..3 {
        kit.tries_again();
        assert!(kit.after(SECOND * 60).await.notices.is_empty());
        kit.cannot("version_not_allowed");
        assert!(kit.after(SECOND * 60).await.notices.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_try_that_goes_on_ends_it_and_the_next_time_is_news() {
    let mut kit = Kit::new();
    kit.cannot("version_not_allowed");
    let list = kit.after(SHOWN).await;
    kit.put_away(&list);
    kit.tries_again();
    kit.after(TRIED_FOR + SECOND).await;
    assert_eq!(kit.workers.next_look(), None);
    kit.cannot("version_not_allowed");
    assert_eq!(kit.after(SHOWN).await.notices.len(), 1);

    kit.tries_again();
    assert_eq!(kit.after(TRIED_FOR - SECOND).await.notices.len(), 1);
    let list = kit.after(SECOND * 2).await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

#[tokio::test(start_paused = true)]
async fn once_it_works_its_card_goes_at_once() {
    let mut kit = Kit::new();
    kit.cannot("cannot_start");
    let list = kit.after(SHOWN).await;
    kit.put_away(&list);
    kit.works();
    kit.cannot("cannot_start");
    assert_eq!(kit.after(SHOWN).await.notices.len(), 1, "it is news again");
    kit.tries_again();
    kit.after(SECOND).await;
    kit.works();
    let list = kit.watched.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

#[tokio::test(start_paused = true)]
async fn only_what_holds_it_anew_is_news() {
    let watched = Watched::new();
    let workers = Follower::new(Arc::clone(&watched.window));
    let mut kit = Kit { watched, workers };
    kit.cannot("cannot_start");
    assert!(
        kit.after(SHOWN).await.notices.is_empty(),
        "it was so as the daemon started"
    );
    kit.cannot("cannot_start");
    assert!(kit.after(SHOWN).await.notices.is_empty());
    kit.cannot("program_missing");
    assert_eq!(kit.after(SHOWN).await.notices.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn one_that_is_no_member_any_more_or_is_gone_has_no_card() {
    for is_removed in [false, true] {
        let mut kit = Kit::new();
        kit.cannot("cannot_start");
        assert_eq!(kit.after(SHOWN).await.notices.len(), 1);
        if is_removed {
            kit.is_told(Vec::new(), &HashSet::new());
        } else {
            let down = HashSet::from([account()]);
            kit.workers.look(&[], &down);
        }
        let list = kit.watched.now().await;
        assert!(list.notices.is_empty());
        assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
    }
}

/// While its tasks try again they do not wait for it, so the inbox says nothing of it.
#[tokio::test(start_paused = true)]
async fn a_card_the_inbox_has_too_stays_through_a_try() {
    let watched = Watched::new();
    let workers = Follower::new(Arc::clone(&watched.window));
    let mut kit = Kit { watched, workers };
    let (window, inbox) = (Arc::clone(&kit.watched.window), crew::owner(PROJECT));
    let of_the_inbox = |cards| window.set(&inbox, cards, |_| DeskNoticeEnd::Over);
    let trouble = || {
        let (problem, at) = (CrewProblem::VersionNotAllowed, Timestamp::now());
        crew::trouble(&account(), "Work", problem, None, at)
    };
    of_the_inbox(vec![trouble()]);
    kit.cannot("version_not_allowed");
    let list = kit.after(SHOWN).await;
    kit.put_away(&list);

    of_the_inbox(Vec::new());
    kit.tries_again();
    kit.after(SECOND * 30).await;
    of_the_inbox(vec![trouble()]);
    kit.cannot("version_not_allowed");
    assert!(kit.after(SHOWN).await.notices.is_empty(), "it is put away");

    of_the_inbox(Vec::new());
    kit.works();
    of_the_inbox(vec![trouble()]);
    kit.cannot("version_not_allowed");
    assert_eq!(kit.after(SHOWN).await.notices.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_trouble_is_over_once_the_workers_are_known_without_it() {
    let watched = Watched::new();
    let mut workers = Follower::new(Arc::clone(&watched.window));
    let id = crew::worker_id(&account());
    assert!(!workers.is_over(&id), "nobody said anything yet");
    let down = HashSet::from([account()]);
    workers.told(vec![worker("unavailable", Some("cannot_start"))]);
    workers.look(&[project()], &down);
    assert!(!workers.is_over(&id));
    assert!(workers.is_over("worker:agent:a0001"));
    workers.told(vec![worker("ready", None)]);
    workers.look(&[project()], &HashSet::new());
    assert!(workers.is_over(&id));
}
