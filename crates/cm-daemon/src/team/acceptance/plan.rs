//! What one conversation's waiting news calls for now, decided from what is known without
//! asking anyone: whether a review is due, what it waits for, and what it carries.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::Duration;

use cm_proto::{TeamNotification, TeamNotificationKind};
use tokio::time::Instant;

use super::batch;

/// Background turns one conversation may start within [`GUARD_WINDOW`] before the rest waits
/// for the person, as the app's own loop guard counts its turns.
pub(super) const MAX_TURNS: usize = 20;
pub(super) const GUARD_WINDOW: Duration = Duration::from_secs(60 * 60);
/// Reviews one main account runs at once, each in its own conversation.
pub(super) const MAX_REVIEWS_PER_ACCOUNT: usize = 2;

/// How long news waits for more to come, so tasks that end close together go together.
#[derive(Debug, Clone, Copy)]
pub(super) struct Timing {
    /// After the newest news came.
    pub(super) settle: Duration,
    /// After the oldest came, at most.
    pub(super) max_settle: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            settle: Duration::from_secs(20),
            max_settle: Duration::from_secs(2 * 60),
        }
    }
}

/// What a task tells the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct JobFacts {
    /// It finished and waits for the main account's review.
    pub(super) is_awaiting_review: bool,
    /// Its run failed, and it waits for someone to decide.
    pub(super) is_failed: bool,
    /// It waits on a dependency that will not be accepted, until someone decides.
    pub(super) is_blocked: bool,
    /// Its review wakes the main account at once: marked high-risk, or its check kept
    /// failing ("needs you").
    pub(super) is_urgent: bool,
    pub(super) branch: String,
    /// The folder its conversation works in, on this computer.
    pub(super) folder: Option<PathBuf>,
    /// Its conversation is in Claude Desktop's Code tab (桌面版).
    pub(super) from_desktop: bool,
}

/// What the main account tells the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LeaderFacts {
    pub(super) is_factory_running: bool,
    /// Its Claude Code gets the team tools to accept or send back with.
    pub(super) has_tools: bool,
    /// Its Linux runs: a review never starts it.
    pub(super) is_ready: bool,
    /// Its Claude Desktop is open or opening: a conversation there may be written any moment.
    pub(super) is_desktop_open: bool,
    pub(super) reviews: usize,
    /// Routine reviews wait this long for company…
    pub(super) digest: Duration,
    /// …unless this many tasks wait for one.
    pub(super) digest_tasks: usize,
}

/// What the daemon remembers of a conversation between looks.
#[derive(Debug, Clone, Default)]
pub(super) struct Memory {
    /// When its background turns started, within the guard's window.
    pub(super) turns: VecDeque<Instant>,
    /// A failed review is not tried again before this.
    pub(super) retry_at: Option<Instant>,
    pub(super) failures: u32,
    pub(super) is_running: bool,
}

impl Memory {
    pub(super) fn turns_since(&mut self, now: Instant) -> usize {
        while self
            .turns
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= GUARD_WINDOW)
        {
            self.turns.pop_front();
        }
        self.turns.len()
    }
}

/// Why news waits where clients should see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Hold {
    FactoryPaused,
    CollaborationOff,
    /// 等主帳號啟動: the main account's Linux does not run, and a review never starts it.
    AccountStopped,
    /// Too many background turns this hour; the person opens the conversation to go on.
    LoopGuard,
    /// Open in a window, a terminal or another account: whoever has it gets the news.
    OpenElsewhere,
    /// Handed out from Claude Desktop, which is open: the conversation takes the news with its
    /// next team call; once Claude Desktop closes, it is reviewed in the background.
    InDesktop,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Next {
    /// Nothing for a review: no finished task waits, a review runs, or the app has it.
    Nothing,
    /// A review waits; `until` is when to look again by itself.
    Wait {
        until: Option<Instant>,
        hold: Option<Hold>,
    },
    Start {
        notes: Vec<TeamNotification>,
        folder: PathBuf,
    },
}

/// Whether the news calls for a review, and how soon: a routine one (a finished task whose
/// check passed or that has none) waits for others; a helper's message, a failure, and a task
/// marked high-risk or whose check kept failing wake the main account at once. Pauses,
/// cancellations and what the user told a helper (the user is there to say more) only go
/// along.
fn urgency(note: &TeamNotification, jobs: &HashMap<String, JobFacts>) -> Option<Urgency> {
    let job = jobs.get(&note.job)?;
    match note.kind {
        TeamNotificationKind::Finished if job.is_awaiting_review => Some(if job.is_urgent {
            Urgency::Now
        } else {
            Urgency::Routine
        }),
        TeamNotificationKind::Failed if job.is_failed => Some(Urgency::Now),
        TeamNotificationKind::Paused if job.is_blocked => Some(Urgency::Now),
        TeamNotificationKind::Message => Some(Urgency::Now),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Urgency {
    Now,
    Routine,
}

/// `notes` are the conversation's, oldest first; `seen` says when each was first seen.
#[allow(clippy::too_many_arguments)]
pub(super) fn next(
    notes: &[TeamNotification],
    jobs: &HashMap<String, JobFacts>,
    leader: &LeaderFacts,
    memory: &mut Memory,
    seen: &HashMap<u64, Instant>,
    is_watched: bool,
    timing: Timing,
    now: Instant,
) -> Next {
    let triggers: Vec<(&TeamNotification, Urgency)> = notes
        .iter()
        .filter_map(|note| Some((note, urgency(note, jobs)?)))
        .collect();
    if triggers.is_empty() || memory.is_running || is_watched {
        return Next::Nothing;
    }
    let hold = |hold| Next::Wait {
        until: None,
        hold: Some(hold),
    };
    if !leader.is_factory_running {
        return hold(Hold::FactoryPaused);
    }
    if !leader.has_tools {
        return hold(Hold::CollaborationOff);
    }
    if !leader.is_ready {
        return hold(Hold::AccountStopped);
    }
    // Claude Desktop's Code tab may resume the conversation whenever the person types there:
    // a review beside it would make two programs write one conversation.
    if leader.is_desktop_open
        && triggers
            .iter()
            .any(|(note, _)| jobs.get(&note.job).is_some_and(|job| job.from_desktop))
    {
        return hold(Hold::InDesktop);
    }
    if let Some(at) = memory.retry_at.filter(|at| *at > now) {
        return Next::Wait {
            until: Some(at),
            hold: None,
        };
    }
    if memory.turns_since(now) >= MAX_TURNS {
        return Next::Wait {
            until: memory.turns.front().map(|at| *at + GUARD_WINDOW),
            hold: Some(Hold::LoopGuard),
        };
    }
    let seen_at = |note: &TeamNotification| seen.get(&note.id).copied().unwrap_or(now);
    let times: Vec<Instant> = triggers.iter().map(|(note, _)| seen_at(note)).collect();
    let oldest = times.iter().min().copied().unwrap_or(now);
    let newest = times.iter().max().copied().unwrap_or(now);
    let mut due = (newest + timing.settle).min(oldest + timing.max_settle);
    let is_routine = triggers
        .iter()
        .all(|(_, urgency)| *urgency == Urgency::Routine);
    if is_routine {
        // Batched into one digest: the oldest waits for company, unless enough wait.
        let mut waiting: Vec<&str> = triggers.iter().map(|(note, _)| note.job.as_str()).collect();
        waiting.sort_unstable();
        waiting.dedup();
        if waiting.len() < leader.digest_tasks {
            due = due.max(oldest + leader.digest);
        }
    }
    if due > now {
        return Next::Wait {
            until: Some(due),
            hold: None,
        };
    }
    if leader.reviews >= MAX_REVIEWS_PER_ACCOUNT {
        return Next::Wait {
            until: None,
            hold: None,
        };
    }
    let Some(folder) = triggers
        .iter()
        .find_map(|(note, _)| jobs.get(&note.job)?.folder.clone())
    else {
        return Next::Nothing;
    };
    let entries: Vec<batch::Entry<'_>> = notes
        .iter()
        .map(|note| batch::Entry {
            note,
            branch: jobs.get(&note.job).map(|job| job.branch.as_str()),
        })
        .collect();
    let size = batch::size(&entries, jiff::Timestamp::now());
    Next::Start {
        notes: notes[..size].to_vec(),
        folder,
    }
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;
    use jiff::Timestamp;

    use super::*;

    fn note(id: u64, job: &str, kind: TeamNotificationKind) -> TeamNotification {
        TeamNotification {
            id,
            job: job.to_owned(),
            leader: InstanceId::generate(),
            conversation: Some("c".to_owned()),
            kind,
            helper: "Lucky".to_owned(),
            title: "Fix".to_owned(),
            text: "done".to_owned(),
            created_at: Timestamp::UNIX_EPOCH,
            state: None,
            branch: None,
        }
    }

    fn jobs(awaiting: &[&str]) -> HashMap<String, JobFacts> {
        ["t1", "t2", "t3"]
            .into_iter()
            .map(|job| {
                (
                    job.to_owned(),
                    JobFacts {
                        is_awaiting_review: awaiting.contains(&job),
                        is_failed: false,
                        is_blocked: false,
                        is_urgent: false,
                        branch: format!("cm/lucky/{job}"),
                        folder: Some(PathBuf::from("/repo")),
                        from_desktop: false,
                    },
                )
            })
            .collect()
    }

    fn ready() -> LeaderFacts {
        LeaderFacts {
            is_factory_running: true,
            has_tools: true,
            is_ready: true,
            is_desktop_open: false,
            reviews: 0,
            digest: Duration::ZERO,
            digest_tasks: 5,
        }
    }

    struct Look {
        notes: Vec<TeamNotification>,
        jobs: HashMap<String, JobFacts>,
        leader: LeaderFacts,
        memory: Memory,
        seen: HashMap<u64, Instant>,
        is_watched: bool,
    }

    impl Look {
        fn new(notes: Vec<TeamNotification>, awaiting: &[&str], seen_at: Instant) -> Self {
            let seen = notes.iter().map(|note| (note.id, seen_at)).collect();
            Self {
                notes,
                jobs: jobs(awaiting),
                leader: ready(),
                memory: Memory::default(),
                seen,
                is_watched: false,
            }
        }

        fn at(&mut self, now: Instant) -> Next {
            next(
                &self.notes,
                &self.jobs,
                &self.leader,
                &mut self.memory,
                &self.seen,
                self.is_watched,
                Timing::default(),
                now,
            )
        }
    }

    #[tokio::test]
    async fn a_finished_task_calls_for_one_only_while_it_waits_for_review() {
        let now = Instant::now();
        let late = now + Duration::from_secs(600);
        let mut cancelled = Look::new(
            vec![note(1, "t1", TeamNotificationKind::Cancelled)],
            &["t1"],
            now,
        );
        assert_eq!(cancelled.at(late), Next::Nothing);
        let mut accepted = Look::new(
            vec![note(1, "t1", TeamNotificationKind::Finished)],
            &[],
            now,
        );
        assert_eq!(accepted.at(late), Next::Nothing);
        let mut finished = Look::new(
            vec![
                note(1, "t2", TeamNotificationKind::Message),
                note(2, "t1", TeamNotificationKind::Finished),
            ],
            &["t1"],
            now,
        );
        let Next::Start { notes, folder } = finished.at(late) else {
            panic!("a review starts");
        };
        assert_eq!(notes.len(), 2, "other news goes along");
        assert_eq!(folder, PathBuf::from("/repo"));
    }

    #[tokio::test]
    async fn what_the_user_told_a_helper_goes_along_but_wakes_no_review() {
        let now = Instant::now();
        let late = now + Duration::from_secs(600);
        let mut told = Look::new(
            vec![note(1, "t1", TeamNotificationKind::UserMessage)],
            &["t2"],
            now,
        );
        assert_eq!(
            told.at(late),
            Next::Nothing,
            "the user is there to say more"
        );
        told.notes
            .push(note(2, "t2", TeamNotificationKind::Finished));
        told.seen.insert(2, now);
        let Next::Start { notes, .. } = told.at(late) else {
            panic!("a review starts");
        };
        assert_eq!(notes.len(), 2, "it goes along");
    }

    #[tokio::test]
    async fn a_conversation_in_claude_desktop_waits_while_it_is_open() {
        let now = Instant::now();
        let late = now + Duration::from_secs(600);
        let mut look = Look::new(
            vec![note(1, "t1", TeamNotificationKind::Finished)],
            &["t1"],
            now,
        );
        look.jobs.get_mut("t1").unwrap().from_desktop = true;
        look.leader.is_desktop_open = true;
        assert_eq!(
            look.at(late),
            Next::Wait {
                until: None,
                hold: Some(Hold::InDesktop)
            },
            "its Code tab may resume it any moment"
        );
        // A message waits there too, and the switches still come first.
        look.notes
            .push(note(2, "t1", TeamNotificationKind::Message));
        assert_eq!(
            look.at(late),
            Next::Wait {
                until: None,
                hold: Some(Hold::InDesktop)
            }
        );
        look.leader.is_factory_running = false;
        assert_eq!(
            look.at(late),
            Next::Wait {
                until: None,
                hold: Some(Hold::FactoryPaused)
            }
        );
        look.leader.is_factory_running = true;
        // Closed, it is reviewed in the background as any other.
        look.leader.is_desktop_open = false;
        assert!(matches!(look.at(late), Next::Start { .. }));
        // Another conversation's task is not held by Claude Desktop being open.
        let mut terminal = Look::new(
            vec![note(1, "t2", TeamNotificationKind::Finished)],
            &["t2"],
            now,
        );
        terminal.leader.is_desktop_open = true;
        assert!(matches!(terminal.at(late), Next::Start { .. }));
    }

    #[tokio::test]
    async fn news_settles_so_tasks_that_end_together_go_together() {
        let now = Instant::now();
        let mut look = Look::new(
            vec![note(1, "t1", TeamNotificationKind::Finished)],
            &["t1", "t2"],
            now,
        );
        assert_eq!(
            look.at(now + Duration::from_secs(5)),
            Next::Wait {
                until: Some(now + Duration::from_secs(20)),
                hold: None
            }
        );
        look.notes
            .push(note(2, "t2", TeamNotificationKind::Finished));
        look.seen.insert(2, now + Duration::from_secs(15));
        assert_eq!(
            look.at(now + Duration::from_secs(20)),
            Next::Wait {
                until: Some(now + Duration::from_secs(35)),
                hold: None
            }
        );
        // News that keeps coming waits two minutes at most.
        look.notes
            .push(note(3, "t3", TeamNotificationKind::Finished));
        look.jobs.get_mut("t3").unwrap().is_awaiting_review = true;
        look.seen.insert(3, now + Duration::from_secs(115));
        assert_eq!(
            look.at(now + Duration::from_secs(116)),
            Next::Wait {
                until: Some(now + Duration::from_secs(120)),
                hold: None
            }
        );
        assert!(matches!(
            look.at(now + Duration::from_secs(120)),
            Next::Start { notes, .. } if notes.len() == 3
        ));
    }

    #[tokio::test]
    async fn the_app_a_running_review_and_the_switches_come_first() {
        let now = Instant::now();
        let late = now + Duration::from_secs(600);
        let mut look = Look::new(
            vec![note(1, "t1", TeamNotificationKind::Finished)],
            &["t1"],
            now,
        );
        look.is_watched = true;
        assert_eq!(look.at(late), Next::Nothing);
        look.is_watched = false;
        look.memory.is_running = true;
        assert_eq!(look.at(late), Next::Nothing);
        look.memory.is_running = false;
        look.leader.is_ready = false;
        assert_eq!(
            look.at(late),
            Next::Wait {
                until: None,
                hold: Some(Hold::AccountStopped)
            }
        );
        look.leader.is_factory_running = false;
        assert_eq!(
            look.at(late),
            Next::Wait {
                until: None,
                hold: Some(Hold::FactoryPaused)
            }
        );
        look.leader = ready();
        look.leader.reviews = MAX_REVIEWS_PER_ACCOUNT;
        assert_eq!(
            look.at(late),
            Next::Wait {
                until: None,
                hold: None
            }
        );
    }

    #[tokio::test]
    async fn twenty_turns_in_an_hour_wait_for_the_person() {
        let now = Instant::now();
        let mut look = Look::new(
            vec![note(1, "t1", TeamNotificationKind::Finished)],
            &["t1"],
            now,
        );
        let late = now + Duration::from_secs(600);
        look.memory.turns = (0..20u64)
            .map(|minute| now + Duration::from_secs(minute * 20))
            .collect();
        assert_eq!(
            look.at(late),
            Next::Wait {
                until: Some(now + GUARD_WINDOW),
                hold: Some(Hold::LoopGuard)
            }
        );
        assert!(matches!(look.at(now + GUARD_WINDOW), Next::Start { .. }));
    }

    #[tokio::test]
    async fn routine_reviews_wait_for_a_digest_unless_enough_wait() {
        let now = Instant::now();
        let mut look = Look::new(
            vec![note(1, "t1", TeamNotificationKind::Finished)],
            &["t1", "t2", "t3"],
            now,
        );
        look.leader.digest = Duration::from_secs(30 * 60);
        look.leader.digest_tasks = 3;
        let digest = now + Duration::from_secs(30 * 60);
        assert_eq!(
            look.at(now + Duration::from_secs(600)),
            Next::Wait {
                until: Some(digest),
                hold: None
            }
        );
        assert!(matches!(look.at(digest), Next::Start { .. }));
        look.notes
            .push(note(2, "t2", TeamNotificationKind::Finished));
        look.notes
            .push(note(3, "t3", TeamNotificationKind::Finished));
        look.seen.insert(2, now);
        look.seen.insert(3, now);
        assert!(
            matches!(look.at(now + Duration::from_secs(600)), Next::Start { notes, .. } if notes.len() == 3),
            "three tasks are enough"
        );
    }

    #[tokio::test]
    async fn questions_failures_and_urgent_tasks_wake_at_once_and_take_the_rest_along() {
        let now = Instant::now();
        let late = now + Duration::from_secs(60);
        for (urgent, kind, failed, marked) in [
            ("t2", TeamNotificationKind::Message, false, false),
            ("t2", TeamNotificationKind::Failed, true, false),
            ("t2", TeamNotificationKind::Finished, false, true),
        ] {
            let mut look = Look::new(
                vec![
                    note(1, "t1", TeamNotificationKind::Finished),
                    note(2, urgent, kind),
                ],
                &["t1", "t2"],
                now,
            );
            look.leader.digest = Duration::from_secs(30 * 60);
            let job = look.jobs.get_mut(urgent).unwrap();
            job.is_failed = failed;
            job.is_urgent = marked;
            if failed {
                job.is_awaiting_review = false;
            }
            assert!(
                matches!(look.at(late), Next::Start { notes, .. } if notes.len() == 2),
                "{kind:?}"
            );
        }
        let mut paused = Look::new(vec![note(1, "t1", TeamNotificationKind::Paused)], &[], now);
        assert_eq!(paused.at(late), Next::Nothing, "a pause only goes along");
    }

    #[tokio::test]
    async fn a_failed_review_waits_before_it_is_tried_again() {
        let now = Instant::now();
        let mut look = Look::new(
            vec![note(1, "t1", TeamNotificationKind::Finished)],
            &["t1"],
            now,
        );
        let retry = now + Duration::from_secs(900);
        look.memory.retry_at = Some(retry);
        assert_eq!(
            look.at(now + Duration::from_secs(600)),
            Next::Wait {
                until: Some(retry),
                hold: None
            }
        );
        assert!(matches!(look.at(retry), Next::Start { .. }));
    }
}
