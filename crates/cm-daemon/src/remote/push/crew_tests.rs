use cm_proto::CrewGoalWaitWhy::{
    self, RecordNotFound, RecordsAccountStopped, RecordsNotMounted, TimedOut,
};
use pretty_assertions::assert_eq;

use super::*;
use crate::remote::push::crew_alerts::Alert;
use crate::remote::testing::crew as sample;

const TASK: &str = "t1a2b3";
const GOAL: &str = "o1a2b3";

/// What a daemon kept that began to before anything of the samples: that, and `told`.
fn kept(told: &[(&str, CrewGoalNeed)]) -> Told {
    let since = ("since|2026-11-01T00:00:00Z", CrewGoalNeed::Unknown);
    let told = told.iter().chain([&since]);
    told.map(|(key, need)| ((*key).to_owned(), *need)).collect()
}

/// The policy of a daemon that starts after `told` was kept, with `task` and `goal` as they are.
fn starts(
    told: &Told,
    task: Option<&CrewTask>,
    goal: Option<&CrewGoal>,
    now: Instant,
) -> CrewPolicy {
    let tasks = task.map_or(&[][..], std::slice::from_ref);
    let goals = goal.map_or(&[][..], std::slice::from_ref);
    let mut policy = CrewPolicy::default();
    policy.restore(told.clone());
    policy.seed(tasks, goals, now);
    policy
}

fn policy() -> CrewPolicy {
    starts(&kept(&[]), None, None, Instant::now())
}

/// What is to be kept, when that changed.
fn to_keep(policy: &mut CrewPolicy) -> Option<Told> {
    policy.take_changed().then(|| policy.told())
}

fn asks(question: &str) -> CrewTask {
    let mut task = sample::task(TASK, "asking", "you");
    if let Some(asked) = &mut task.question {
        asked.id = question.into();
    }
    task
}

fn works() -> CrewTask {
    let mut task = sample::task(TASK, "working", "member");
    task.question = None;
    task
}

fn task() -> Subject {
    Subject::Task(TASK.into())
}

fn goal() -> Subject {
    Subject::Goal(GOAL.into())
}

const NOW: Duration = Duration::from_secs(5);

#[test]
fn a_need_is_told_once_after_five_seconds_and_settled_once() {
    let (mut policy, now) = (policy(), Instant::now());
    assert_eq!(policy.task(&asks("q1"), now), None);
    assert_eq!(policy.next_deadline(), Some(now + NOW));
    assert_eq!(policy.due(now + NOW / 2), []);
    assert_eq!(policy.due(now + NOW), [task()]);
    assert_eq!(policy.task(&asks("q1"), now + NOW), None, "the same need");
    assert_eq!(policy.due(now + NOW * 20), []);
    assert_eq!(policy.task(&works(), now + NOW), Some(task()));
    assert_eq!(policy.task(&works(), now + NOW), None);
    // It comes back as it was, as after a restart of its run.
    policy.task(&asks("q1"), now + NOW);
    assert_eq!(policy.due(now + NOW * 20), [], "told already");
}

/// The Live Activity shows first what came last, and nothing before its notification may go.
#[test]
fn a_need_is_as_old_as_what_it_asks_and_said_to_be_told_once_it_is() {
    let (mut policy, now) = (policy(), Instant::now());
    let after = |count: u32| now + NOW * count;
    assert_eq!(
        (policy.since(&task()), policy.will_tell(&task())),
        (None, false)
    );
    policy.task(&asks("q1"), now);
    policy.task(&asks("q1"), now + NOW / 2);
    assert_eq!(policy.since(&task()), Some(now), "the same need");
    assert!(policy.will_tell(&task()));
    policy.due(after(1));
    assert!(!policy.will_tell(&task()) && policy.still_holds(&task()));
    policy.task(&asks("q2"), after(2));
    assert_eq!(policy.since(&task()), Some(after(2)), "another question");
    assert!(policy.will_tell(&task()));
    policy.task(&works(), after(3));
    assert_eq!(
        (policy.since(&task()), policy.will_tell(&task())),
        (None, false)
    );
    policy.task(&asks("q1"), after(4));
    assert_eq!(policy.since(&task()), Some(after(4)), "back as it was");
    assert!(!policy.will_tell(&task()), "told already");

    policy.goal(&waiting("no_lead"), after(5));
    assert_eq!(policy.since(&goal()), Some(after(5)));
    policy.goal(&waiting("needs_authorization"), after(6));
    assert_eq!(policy.since(&goal()), Some(after(6)));
    policy.goal(&idle(), after(7));
    assert_eq!(
        (policy.since(&goal()), policy.will_tell(&goal())),
        (None, false)
    );
    policy.goal(&not_ready(RecordsNotMounted), after(8));
    let long = after(8) + RECORDS_AFTER;
    assert_eq!(policy.due(long), [goal()]);
    assert_eq!(policy.since(&goal()), Some(long), "from when it needs them");
    policy.project_removed("g1a2b3");
    assert_eq!((policy.since(&task()), policy.since(&goal())), (None, None));
}

#[test]
fn what_an_earlier_daemon_told_is_the_oldest() {
    let now = Instant::now();
    let told = kept(&[("told|task|t1a2b3|t1a2b3:q1", CrewGoalNeed::Unknown)]);
    let mut policy = starts(&told, Some(&asks("q1")), None, now);
    policy.task(&asks("q1"), now);
    assert!(policy.still_holds(&task()) && !policy.will_tell(&task()));
    assert_eq!(policy.since(&task()), None);
}

#[test]
fn another_question_is_another_need() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.task(&asks("q1"), now);
    assert_eq!(policy.due(now + NOW), [task()]);
    policy.task(&asks("q2"), now + NOW);
    assert_eq!(policy.due(now + NOW * 2), [task()]);
}

#[test]
fn what_is_settled_in_time_is_not_told() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.task(&asks("q1"), now);
    policy.task(&works(), now + NOW / 2);
    assert_eq!(policy.due(now + NOW * 2), []);
}

/// Whether an older version told of it is not known: not all of it at once as that is brought up
/// to date.
#[test]
fn what_needed_the_person_before_anything_was_kept_is_no_news() {
    let now = Instant::now();
    let old = asks("q1");
    let waits = waiting("no_lead");
    let of_older = Told::from([("o99999".to_owned(), CrewGoalNeed::Landing)]);
    let mut policy = starts(&of_older, Some(&old), Some(&waits), now);
    assert!(policy.is_seeded());
    let told = to_keep(&mut policy).expect("it begins now");
    assert!(told.keys().any(|key| key.starts_with("since|")));
    policy.task(&old, now);
    policy.goal(&waits, now);
    assert_eq!(policy.due(now + NOW * 2), []);
    assert_eq!(
        policy.task(&works(), now),
        Some(task()),
        "taken down all the same"
    );

    // From then on what is told is known.
    let mut again = starts(&told, Some(&old), Some(&waits), now);
    assert_eq!(again.due(now + NOW * 2), []);
}

/// A daemon that ends within the five seconds told nobody, nor does it say so.
#[test]
fn what_an_earlier_daemon_did_not_tell_is_news() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.task(&asks("q1"), now);
    policy.goal(&waiting("no_lead"), now);
    assert_eq!(to_keep(&mut policy), None);
    let (asked, waits) = (asks("q1"), waiting("no_lead"));
    let mut next = starts(&kept(&[]), Some(&asked), Some(&waits), now);
    assert_eq!(next.since(&task()), Some(now), "the last that came");
    assert_eq!(next.due(now + NOW / 2), []);
    assert_eq!(next.due(now + NOW), [task(), goal()]);
    let told = to_keep(&mut next).expect("it is kept once it was told");
    assert_eq!(
        told,
        kept(&[
            (GOAL, CrewGoalNeed::NoLead),
            ("told|task|t1a2b3|t1a2b3:q1", CrewGoalNeed::Unknown),
        ])
    );

    // The one after that knows, and what the task asks next is news to it.
    let mut last = starts(&told, Some(&asked), Some(&waits), now);
    assert_eq!(last.due(now + NOW * 2), []);
    last.task(&asks("q2"), now);
    assert_eq!(last.due(now + NOW), [task()]);
    assert_eq!(to_keep(&mut last).map(|told| told.len()), Some(3));
}

/// What a task was told with goes with it, and stays while the task needs nothing: one that waits
/// says only seconds after the daemon started what for.
#[test]
fn what_a_task_was_told_with_is_kept_until_it_is_closed() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.task(&asks("q1"), now);
    assert_eq!(policy.due(now + NOW), [task()]);
    let told = to_keep(&mut policy).expect("to be kept");
    for (state, is_kept) in [("working", true), ("done", true), ("closed", false)] {
        let mut next = starts(&told, None, None, now);
        let mut other = sample::task(TASK, state, "member");
        other.question = None;
        next.task(&other, now);
        assert_eq!(next.told() == told, is_kept, "{state}");
        next.task(&asks("q1"), now);
        assert_eq!(next.due(now + NOW).is_empty(), is_kept, "{state}");
    }
    let mut next = starts(&told, None, None, now);
    next.keep_only(|_| false);
    assert_eq!(to_keep(&mut next), Some(kept(&[])));
}

/// The store keeps less of a time than there was.
#[test]
fn a_need_without_a_question_has_the_same_key_in_every_daemon() {
    let stopped = |since: &str| {
        let mut task = sample::task(TASK, "stopped", "you");
        task.question = None;
        task.since = since.parse().unwrap();
        task
    };
    let (mut policy, now) = (policy(), Instant::now());
    policy.task(&stopped("2026-12-01T00:00:00.123456789Z"), now);
    assert_eq!(policy.due(now + NOW), [task()]);
    let told = to_keep(&mut policy).expect("to be kept");
    let read = stopped("2026-12-01T00:00:00.123Z");
    let mut next = starts(&told, Some(&read), None, now);
    assert_eq!(next.due(now + NOW * 2), []);
    next.task(&stopped("2026-12-01T00:00:00.124Z"), now);
    assert_eq!(next.due(now + NOW * 3), [task()], "it stopped again");
}

/// The clock was ahead as all this began and is right again: what is asked by it is news.
#[test]
fn a_clock_set_back_makes_nothing_told() {
    let mut policy = policy();
    let now = Instant::now();
    policy.go_by("2026-10-01T12:00:00Z".parse().unwrap());
    let asked = |at: &str| {
        let mut task = asks("q1");
        if let Some(asked) = &mut task.question {
            asked.at = at.parse().unwrap();
        }
        task
    };
    policy.task(&asked("2026-10-01T11:00:00Z"), now);
    assert_eq!(policy.due(now + NOW), [], "long before");
    policy.task(&works(), now);
    let mut later = asked("2026-10-01T12:00:01Z");
    later.id = "t99999".into();
    policy.task(&later, now);
    assert_eq!(policy.due(now + NOW), [Subject::Task("t99999".into())]);
    let told = to_keep(&mut policy).expect("to be kept");
    assert!(told.contains_key("since|2026-10-01T11:59:00Z"), "{told:?}");
}

#[test]
fn a_command_passed_on_to_the_person_after_the_last_daemon_ended_is_news() {
    let mut task = asks("q1");
    if let Some(asked) = &mut task.question {
        asked.at = "2026-10-31T23:55:00Z".parse().unwrap();
        asked.passed_on = Some(cm_proto::CrewPassedOn {
            advice: None,
            at: "2026-11-01T00:05:00Z".parse().unwrap(),
        });
    }
    let now = Instant::now();
    let mut policy = starts(&kept(&[]), Some(&task), None, now);
    assert_eq!(policy.task(&task, now), None);
    assert_eq!(policy.due(now + NOW), [self::task()]);
}

/// What Claude Code's terminal holds goes out again with each reminder of it, once
/// each, and not again after a restart.
#[test]
fn each_reminder_of_a_question_the_terminal_holds_is_told_once() {
    let reminded = |minutes: u32, at: &str| {
        let mut task = asks("q1");
        if let Some(asked) = &mut task.question {
            asked.reminded = Some(cm_proto::CrewQuestionReminder {
                minutes,
                at: at.parse().unwrap(),
            });
        }
        task
    };
    let (mut policy, now) = (policy(), Instant::now());
    policy.task(&asks("q1"), now);
    assert_eq!(policy.due(now + NOW), [task()]);
    let ten = reminded(10, "2026-11-01T00:10:00Z");
    policy.task(&ten, now + NOW);
    assert_eq!(policy.due(now + NOW * 2), [task()]);
    policy.task(&ten, now + NOW * 2);
    assert_eq!(policy.due(now + NOW * 20), [], "told already");
    let last = reminded(60, "2026-11-01T01:00:00Z");
    policy.task(&last, now + NOW * 20);
    assert_eq!(policy.due(now + NOW * 21), [task()]);

    let told = to_keep(&mut policy).expect("to be kept");
    let mut again = starts(&told, Some(&last), None, now);
    again.task(&last, now);
    assert_eq!(again.due(now + NOW * 2), []);
}

fn waiting(reason: &str) -> CrewGoal {
    let mut goal = sample::goal_json(GOAL);
    goal["waiting"] = serde_json::json!({ "reason": reason });
    goal["landing"] = serde_json::Value::Null;
    serde_json::from_value(goal).unwrap()
}

fn idle() -> CrewGoal {
    let mut goal = waiting("no_lead");
    goal.state = cm_proto::CrewGoalState::Idle;
    goal.waiting = None;
    goal
}

#[test]
fn a_goal_is_told_of_once_for_each_thing_it_waits_for() {
    let (mut policy, now) = (policy(), Instant::now());
    let asked = waiting("needs_authorization");
    assert_eq!(policy.goal(&asked, now), []);
    policy.goal(&asked, now + NOW / 2);
    assert_eq!(policy.due(now + NOW), [goal()]);
    policy.goal(&waiting("no_lead"), now + NOW);
    assert_eq!(policy.due(now + NOW * 2), [goal()], "another need");
    assert_eq!(policy.goal(&idle(), now + NOW * 2), [goal()]);
    assert_eq!(policy.goal(&idle(), now + NOW * 2), []);
    // What it waits for by itself needs nobody.
    policy.goal(&waiting("paused"), now + NOW * 2);
    policy.goal(&waiting("resting"), now + NOW * 2);
    assert_eq!(policy.due(now + NOW * 4), []);
}

/// A daemon that starts again after `told` was kept, its goals idle until they are taken up.
fn started_again(told: &Told) -> CrewPolicy {
    starts(told, None, Some(&idle()), Instant::now())
}

#[test]
fn what_a_goal_waits_for_is_told_once_however_often_the_daemon_starts() {
    let (mut policy, now) = (policy(), Instant::now());
    let asked = waiting("needs_authorization");
    policy.goal(&asked, now);
    assert_eq!(to_keep(&mut policy), None, "not told yet");
    assert_eq!(policy.due(now + NOW), [goal()]);
    let told = to_keep(&mut policy).expect("to be kept");
    assert_eq!(told, kept(&[(GOAL, CrewGoalNeed::Authorize)]));
    assert_eq!(to_keep(&mut policy), None, "kept");

    let mut again = started_again(&told);
    again.goal(&idle(), now);
    again.goal(&asked, now);
    assert_eq!(again.due(now + NOW * 2), [], "told before");
    again.goal(&waiting("no_lead"), now);
    assert_eq!(again.due(now + NOW * 2), [goal()], "another need");
    let no_lead = kept(&[(GOAL, CrewGoalNeed::NoLead)]);
    assert_eq!(to_keep(&mut again), Some(no_lead));

    // It went on meanwhile, so that it waits for it anew.
    let mut again = started_again(&told);
    let mut runs = idle();
    runs.state = cm_proto::CrewGoalState::Running;
    again.goal(&runs, now);
    assert_eq!(to_keep(&mut again), Some(kept(&[])));
    again.goal(&asked, now);
    assert_eq!(again.due(now + NOW * 2), [goal()]);
    again.goal(&idle(), now + NOW);
    assert_eq!(to_keep(&mut again), Some(kept(&[])), "settled");
}

/// A goal whose lead's Claude Code is not ready for `why`.
fn not_ready(why: CrewGoalWaitWhy) -> CrewGoal {
    let mut goal = waiting("claude_not_ready");
    goal.waiting.as_mut().unwrap().why = Some(why);
    goal
}

#[test]
fn a_goal_that_waits_for_its_conversations_goes_on_by_itself() {
    let (mut policy, now) = (policy(), Instant::now());
    let later = now + Duration::from_secs(4 * 60);
    policy.goal(&not_ready(RecordsNotMounted), now);
    assert_eq!(policy.due(later), []);
    assert_eq!(policy.goal(&idle(), later), [], "nothing went out");
    assert_eq!(policy.due(now + RECORDS_AFTER * 2), []);
    // Its project went meanwhile.
    policy.goal(&not_ready(RecordsNotMounted), now);
    policy.project_removed("g1a2b3");
    assert_eq!(policy.due(now + RECORDS_AFTER), []);
    // Its record is there and not found: the person chooses.
    policy.goal(&not_ready(RecordsNotMounted), now);
    policy.goal(&not_ready(RecordNotFound), now);
    assert_eq!(policy.due(now + NOW), [goal()]);
}

#[test]
fn a_goal_whose_lead_is_started_again_by_itself_needs_nobody_until_that_is_given_up() {
    let (mut policy, now) = (policy(), Instant::now());
    let mut busy = not_ready(TimedOut);
    busy.waiting.as_mut().unwrap().until = Some(Timestamp::now());
    policy.goal(&busy, now);
    let later = now + RECORDS_AFTER * 2;
    assert_eq!(policy.due(later), []);
    policy.goal(&not_ready(TimedOut), later);
    assert_eq!(policy.due(later + NOW), [goal()]);
}

#[test]
fn a_goal_that_waits_five_minutes_for_its_conversations_is_told_of_once() {
    for why in [RecordsNotMounted, RecordsAccountStopped] {
        let (mut policy, now) = (policy(), Instant::now());
        let long = now + RECORDS_AFTER;
        policy.goal(&not_ready(why), now);
        assert_eq!(policy.next_deadline(), Some(long));
        assert_eq!(policy.due(long - NOW), [], "{why:?}");
        assert!(!policy.still_holds(&goal()));
        assert_eq!(policy.due(long), [goal()], "{why:?}");
        policy.goal(&not_ready(why), long + NOW);
        assert_eq!(policy.due(long + RECORDS_AFTER * 2), [], "told already");
        assert_eq!(policy.goal(&idle(), long + NOW), [goal()], "taken down");
        assert_eq!(policy.goal(&idle(), long + NOW), []);
    }
}

#[test]
fn another_reason_its_conversations_stay_away_begins_no_new_wait() {
    let (mut policy, now) = (policy(), Instant::now());
    let minutes = |count: u64| now + Duration::from_secs(count * 60);
    policy.goal(&not_ready(RecordsNotMounted), now);
    policy.goal(&not_ready(RecordsAccountStopped), minutes(2));
    policy.goal(&not_ready(RecordsNotMounted), minutes(4));
    assert_eq!(policy.due(now + RECORDS_AFTER), [goal()]);
    policy.goal(&not_ready(RecordsAccountStopped), minutes(6));
    assert_eq!(policy.due(minutes(20)), [], "told already");
}

#[test]
fn a_goal_that_needed_a_lead_begins_to_wait_for_its_conversations() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.goal(&waiting("signed_out"), now);
    assert_eq!(policy.due(now + NOW), [goal()]);
    let waits = not_ready(RecordsNotMounted);
    assert_eq!(policy.goal(&waits, now + NOW), [goal()], "taken down");
    assert_eq!(policy.due(now + RECORDS_AFTER), []);
    assert_eq!(policy.due(now + NOW + RECORDS_AFTER), [goal()]);
}

#[test]
fn what_else_a_goal_needs_stands_while_its_conversations_come() {
    let (mut policy, now) = (policy(), Instant::now());
    let landing = sample::goal(GOAL).landing;
    let blocked = |mut of: CrewGoal| {
        of.landing = landing.clone();
        of
    };
    policy.goal(&blocked(idle()), now);
    assert_eq!(policy.due(now + NOW), [goal()]);
    for why in [RecordsNotMounted, RecordsAccountStopped] {
        assert_eq!(policy.goal(&blocked(not_ready(why)), now + NOW), []);
        assert_eq!(policy.goal(&blocked(idle()), now + NOW), []);
    }
    assert_eq!(policy.due(now + NOW * 4), [], "told already");
}

#[test]
fn a_long_wait_for_conversations_is_told_once_however_often_the_daemon_starts() {
    let (mut policy, now) = (policy(), Instant::now());
    let waits = not_ready(RecordsNotMounted);
    policy.goal(&waits, now);
    assert_eq!(policy.due(now + RECORDS_AFTER), [goal()]);
    let told = to_keep(&mut policy).expect("to be kept");
    assert_eq!(told, kept(&[(GOAL, CrewGoalNeed::NoLead)]));

    let mut again = started_again(&told);
    again.goal(&waits, now);
    assert_eq!(again.due(now + RECORDS_AFTER * 2), [], "told before");
    assert_eq!(again.goal(&idle(), now), [goal()], "taken down");
    assert_eq!(to_keep(&mut again), Some(kept(&[])));

    // What was not told yet waits anew.
    let mut again = starts(&kept(&[]), None, Some(&waits), now);
    again.goal(&waits, now + NOW);
    assert_eq!(again.due(now + NOW * 2), []);
    assert_eq!(again.due(now + RECORDS_AFTER), [goal()]);

    // It waited before anything was kept: no news.
    let mut again = starts(&Told::new(), None, Some(&waits), now);
    again.goal(&waits, now);
    assert_eq!(again.due(now + RECORDS_AFTER * 2), []);
}

#[test]
fn a_worker_that_falls_out_is_told_of_and_one_that_was_out_is_not() {
    let (mut policy, now) = (policy(), Instant::now());
    let out = [sample::worker("unavailable")];
    let back = [sample::worker("ready")];
    let subject = Subject::Worker(out[0].worker.clone());
    assert_eq!(policy.workers(&out, now), []);
    assert_eq!(policy.due(now + NOW * 2), [], "it was when first looked at");
    assert_eq!(
        policy.workers(&back, now),
        std::slice::from_ref(&subject),
        "back: whatever was told is taken down"
    );
    policy.workers(&out, now);
    assert_eq!(policy.due(now + NOW), std::slice::from_ref(&subject));
    policy.workers(&[], now + NOW);
    assert!(!policy.still_holds(&subject), "it is gone");
    policy.workers(&back, now + NOW);
    policy.workers(&out, now + NOW);
    policy.workers(&back, now + NOW);
    assert_eq!(policy.due(now + NOW * 4), [], "back within five seconds");
}

#[test]
fn a_project_that_goes_settles_what_is_of_it() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.task(&asks("q1"), now);
    policy.goal(&waiting("no_lead"), now);
    assert_eq!(policy.project_removed("g99999"), []);
    let mut settled = policy.project_removed("g1a2b3");
    settled.sort();
    assert_eq!(settled, [task(), goal(), Subject::Reply(GOAL.into())]);
    assert_eq!(policy.due(now + NOW * 2), []);
}

#[test]
fn missed_events_are_made_up_for_from_what_needs_the_person_now() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.task(&asks("q1"), now);
    let mut other = asks("q9");
    other.id = "t99999".into();
    assert_eq!(policy.missed(&[other], &[], now), [task()]);
    assert_eq!(policy.due(now + NOW), [Subject::Task("t99999".into())]);
}

#[test]
fn a_goal_that_went_while_events_were_missed_is_taken_down() {
    let (mut policy, now) = (policy(), Instant::now());
    let mut other = waiting("no_lead");
    other.id = "o99999".into();
    policy.goal(&waiting("no_lead"), now);
    policy.answered("o99999", "g1a2b3", now);
    assert_eq!(policy.due(now + NOW).len(), 2);
    // The one was archived meanwhile, the other came to wait.
    let settled = policy.missed(&[], std::slice::from_ref(&other), now + NOW);
    assert_eq!(settled, [goal(), Subject::Reply(GOAL.into())]);
    assert_eq!(
        policy.due(now + NOW * 2),
        [Subject::Goal("o99999".into())],
        "what it waits for is news"
    );
    assert_eq!(
        policy.missed(&[], &[], now + NOW * 2).len(),
        2,
        "its need and its answer"
    );
}

#[test]
fn an_answer_goes_with_its_project_though_the_goal_needs_nothing() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.answered(GOAL, "g1a2b3", now);
    let reply = Subject::Reply(GOAL.into());
    assert_eq!(policy.due(now + SEEN_AFTER), std::slice::from_ref(&reply));
    assert_eq!(policy.project_removed("g99999"), []);
    assert_eq!(policy.project_removed("g1a2b3"), [reply]);
    assert_eq!(policy.project_removed("g1a2b3"), [], "once");
}

#[test]
fn an_answer_is_looked_at_shortly_after_its_turn() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.answered(GOAL, "g1a2b3", now);
    assert_eq!(policy.due(now), []);
    let reply = Subject::Reply(GOAL.into());
    assert_eq!(policy.due(now + SEEN_AFTER), std::slice::from_ref(&reply));
    let mut archived = idle();
    archived.is_archived = true;
    policy.answered(GOAL, "g1a2b3", now);
    assert_eq!(policy.goal(&archived, now), std::slice::from_ref(&reply));
    assert_eq!(policy.due(now + SEEN_AFTER), []);
}

#[test]
fn each_subject_has_a_tag_of_its_own() {
    let subjects = [
        task(),
        goal(),
        Subject::Reply(GOAL.into()),
        Subject::Goal(TASK.into()),
        Subject::Worker(sample::worker("ready").worker),
    ];
    let ids: HashSet<[u8; 16]> = subjects.iter().map(Subject::id).collect();
    assert_eq!(ids.len(), subjects.len());
    assert_eq!(task().id(), task().id());
}

fn asking(ask: &str) -> CrewGoal {
    let mut goal = idle();
    goal.asks = vec![
        serde_json::from_value(serde_json::json!({
            "id": ask, "goal": GOAL, "kind": "question", "text": "Which?",
            "at": "2026-12-01T00:00:00Z",
        }))
        .unwrap(),
    ];
    goal
}

#[test]
fn a_question_of_the_lead_is_told_once_and_settled_when_answered() {
    let (mut policy, now) = (policy(), Instant::now());
    let decision = Subject::Decision(GOAL.into());
    assert_eq!(policy.goal(&asking("a1"), now), []);
    assert_eq!(policy.due(now + NOW), std::slice::from_ref(&decision));
    assert_eq!(policy.goal(&asking("a1"), now + NOW), []);
    assert_eq!(policy.due(now + NOW * 4), [], "told already");
    assert_eq!(
        policy.goal(&idle(), now + NOW),
        std::slice::from_ref(&decision)
    );
    let mut card = idle();
    card.card_since = Some("2026-12-01T00:00:00Z".parse().unwrap());
    policy.goal(&card, now);
    assert_eq!(policy.due(now + NOW), std::slice::from_ref(&decision));
    let mut old = asking("a2");
    old.asks[0].at = "2026-10-01T00:00:00Z".parse().unwrap();
    policy.goal(&old, now);
    assert_eq!(
        policy.due(now + NOW * 4),
        [],
        "asked before anything was kept"
    );
}

/// All that a goal asks beside what it waits for is told as one: something that comes to it is
/// news, and what was told with it is none in the next daemon.
#[test]
fn what_a_goal_asks_is_told_once_however_often_the_daemon_starts() {
    let (mut policy, now) = (policy(), Instant::now());
    let decision = Subject::Decision(GOAL.into());
    let mut lineup = sample::lineup();
    lineup.created_at = "2026-12-01T00:00:00Z".parse().unwrap();
    policy.goal(&asking("a1"), now);
    assert_eq!(policy.due(now + NOW), std::slice::from_ref(&decision));
    let told = to_keep(&mut policy).expect("to be kept");
    let ask = ("told|decision|o1a2b3|ask:a1", CrewGoalNeed::Unknown);
    assert_eq!(told, kept(&[ask]));

    let mut next = starts(&told, None, Some(&asking("a1")), now);
    assert_eq!(next.due(now + NOW), []);
    assert!(next.still_holds(&decision));
    assert_eq!(next.lineup(&lineup, now), None);
    assert_eq!(next.due(now + NOW), std::slice::from_ref(&decision));
    let told = to_keep(&mut next).expect("to be kept");
    let of_lineup = ("told|decision|o1a2b3|lineup:l1a2b3", CrewGoalNeed::Unknown);
    assert_eq!(told, kept(&[ask, of_lineup]));

    let mut last = starts(&told, None, Some(&asking("a1")), now);
    last.lineup(&lineup, now);
    assert_eq!(last.due(now + NOW), []);
    // Another question of its lead's, and the ones before are answered.
    last.goal(&asking("a2"), now);
    assert_eq!(last.due(now + NOW), std::slice::from_ref(&decision));
    let ask = ("told|decision|o1a2b3|ask:a2", CrewGoalNeed::Unknown);
    assert_eq!(to_keep(&mut last), Some(kept(&[ask, of_lineup])));
    let mut archived = idle();
    archived.is_archived = true;
    last.goal(&archived, now);
    assert_eq!(to_keep(&mut last), Some(kept(&[])));
}

#[test]
fn each_reminder_of_a_due_time_is_told_once() {
    let (mut policy, now) = (policy(), Instant::now());
    let decision = Subject::Decision(GOAL.into());
    let mut goal = asking("a1");
    policy.goal(&goal, now);
    assert_eq!(policy.due(now + NOW), std::slice::from_ref(&decision));
    let reminded = |stage, at: &str| {
        Some(cm_proto::CrewDueReminder {
            stage,
            at: at.parse().unwrap(),
        })
    };
    goal.asks[0].reminded = reminded(cm_proto::CrewDueStage::Soon, "2026-12-01T01:00:00Z");
    assert_eq!(policy.goal(&goal, now + NOW), []);
    assert_eq!(policy.due(now + NOW * 2), std::slice::from_ref(&decision));
    policy.goal(&goal, now + NOW * 2);
    assert_eq!(policy.due(now + NOW * 4), [], "told already");
    goal.asks[0].reminded = reminded(cm_proto::CrewDueStage::Overdue, "2026-12-01T02:00:00Z");
    policy.goal(&goal, now + NOW * 4);
    assert_eq!(policy.due(now + NOW * 5), std::slice::from_ref(&decision));
    // One kept from before the daemon started is no news.
    let mut old = asking("a2");
    old.asks[0].at = "2026-10-01T00:00:00Z".parse().unwrap();
    old.asks[0].reminded = reminded(cm_proto::CrewDueStage::Soon, "2026-10-02T00:00:00Z");
    policy.goal(&old, now + NOW * 5);
    assert_eq!(policy.due(now + NOW * 7), []);
}

#[test]
fn a_lineup_that_waits_is_told_of_until_it_is_decided() {
    let (mut policy, now) = (policy(), Instant::now());
    let decision = Subject::Decision("o1a2b3".into());
    let mut lineup = sample::lineup();
    lineup.created_at = "2026-12-01T00:00:00Z".parse().unwrap();
    assert_eq!(policy.lineup(&lineup, now), None);
    assert_eq!(policy.due(now + NOW), std::slice::from_ref(&decision));
    assert!(policy.still_holds(&decision));
    lineup.state = cm_proto::TeamLineupState::Applied;
    assert_eq!(policy.lineup(&lineup, now + NOW), Some(decision.clone()));
    assert!(!policy.still_holds(&decision));
}

#[test]
fn an_alert_is_told_after_five_seconds_and_never_settled() {
    let (mut policy, now) = (policy(), Instant::now());
    policy.alert(Alert::FilesLow, now);
    policy.alert(Alert::FilesLow, now);
    let alert = Subject::Alert(Alert::FilesLow);
    assert_eq!(policy.due(now + NOW), std::slice::from_ref(&alert));
    assert_ne!(alert.id(), Subject::Alert(Alert::Crashed).id());
    assert_eq!(policy.missed(&[], &[], now + NOW), []);
}

#[test]
fn a_thread_handed_to_the_person_is_told_once_and_taken_down_once_none_waits() {
    let (mut policy, now) = (policy(), Instant::now());
    let item = |key: &str, at: &str| -> cm_proto::CrewInboxItem {
        serde_json::from_value(serde_json::json!({
            "key": key, "kind": "thread", "goal": GOAL, "id": "h1", "text": "Which port?", "at": at,
        }))
        .expect("an item")
    };
    let inbox = |items| cm_proto::CrewInbox {
        project: "g1a2b3".into(),
        items,
    };
    let fresh = inbox(vec![item("thread:h1", "2026-12-01T00:00:00Z")]);
    assert!(policy.inbox(&fresh, now).is_empty());
    let later = now + NEEDS_YOU_AFTER;
    assert_eq!(policy.due(later), [Subject::Thread(GOAL.into())]);
    assert!(policy.still_holds(&Subject::Thread(GOAL.into())));
    // The same thread again is no news.
    assert!(policy.inbox(&fresh, later).is_empty());
    assert!(policy.due(later + NEEDS_YOU_AFTER).is_empty());
    // None waits any more: what went out is taken down.
    assert_eq!(
        policy.inbox(&inbox(Vec::new()), later),
        [Subject::Thread(GOAL.into())]
    );
    assert!(!policy.still_holds(&Subject::Thread(GOAL.into())));
    // Passed to them again, as when 駕駛員 once more cannot run, it is.
    assert!(policy.inbox(&fresh, later).is_empty());
    let again = later + NEEDS_YOU_AFTER;
    assert_eq!(policy.due(again), [Subject::Thread(GOAL.into())]);

    // The next daemon knows what was told, though it does not list it at once: whether 駕駛員 can
    // run is not known as it starts.
    let told = to_keep(&mut policy).expect("to be kept");
    let mut next = starts(&told, None, Some(&idle()), now);
    assert!(next.inbox(&inbox(Vec::new()), now).is_empty());
    assert!(next.inbox(&fresh, now).is_empty());
    assert_eq!(next.due(later), []);
    let handed_again = inbox(vec![item("thread:h1", "2026-12-02T00:00:00Z")]);
    let mut next = starts(&told, None, Some(&idle()), now);
    assert!(next.inbox(&handed_again, now).is_empty());
    assert_eq!(next.due(later), [Subject::Thread(GOAL.into())]);

    // One that waited before anything was kept is no news either.
    let old = inbox(vec![item("thread:h2", "2026-10-01T00:00:00Z")]);
    assert!(policy.inbox(&old, later).is_empty());
    assert!(policy.due(later + NEEDS_YOU_AFTER * 2).is_empty());
}
