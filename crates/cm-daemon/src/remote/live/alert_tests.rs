use cm_chat_proto::ChatRef;
use cm_remote::api::CrewGoalNeed;

use super::*;
use crate::remote::push::{Pending, Trigger};

const TAG: &str = "tag";
const TASK: &str = "task";

fn phone(byte: u8) -> PhoneId {
    PhoneId::from_bytes([byte; 16])
}

fn chat() -> Held {
    Held::Chat(Pending {
        chat: ChatRef {
            instance: cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([1; 16])),
            session: "11111111-1111-4111-8111-111111111111".to_owned(),
        },
        trigger: Trigger::NeedsYou,
        ringing: Ringing::default(),
    })
}

fn crew(subject: Subject) -> Held {
    Held::Crew(CrewPending {
        subject,
        is_withdrawal: false,
        ringing: Ringing::default(),
    })
}

fn task() -> Held {
    crew(Subject::Task("t1".to_owned()))
}

fn after(start: Instant, seconds: u64) -> Instant {
    start + Duration::from_secs(seconds)
}

/// Whether each that goes rings, and what it is about.
fn told(released: &[Released]) -> Vec<(bool, &str)> {
    released
        .iter()
        .map(|released| match released.held.ringing() {
            Ringing::Aloud(about) => (true, about.as_str()),
            Ringing::Quiet(about) => (false, about.as_str()),
            Ringing::Unsettled | Ringing::LiveOnly => panic!("it is yet to be settled"),
        })
        .collect()
}

/// One conversation's card held for one phone since `start`, and asked for as submission 7.
fn asked(start: Instant) -> Alerts {
    let mut alerts = Alerts::default();
    alerts.hold(phone(1), TAG.into(), chat(), "a".into(), start);
    alerts.asked(phone(1), TAG, 7, start);
    alerts
}

/// The `number`th notification goes to ring for `about`, as one made at `made`.
fn goes_as(alerts: &mut Alerts, about: &str, number: u64, made: u64, at: Instant) {
    let sent = Sent { number, made, at };
    alerts.rings_for(phone(1), TAG, chat(), about.to_owned(), sent);
    assert!(alerts.has_out());
}

/// The same, made as its number says.
fn goes(alerts: &mut Alerts, about: &str, number: u64) {
    goes_as(alerts, about, number, number, Instant::now());
}

/// What the server says of the `number`th, while the computer is connected to it.
fn says(alerts: &mut Alerts, number: u64, result: Result<(), PushRefusal>, now: Instant) {
    alerts.went(phone(1), TAG, Some(number), result, true, now);
}

/// The one that is to ring for `about` went to the server as the `number`th, whose word on it is
/// `result`.
fn hears(
    alerts: &mut Alerts,
    about: &str,
    number: u64,
    result: Result<(), PushRefusal>,
    now: Instant,
) {
    goes(alerts, about, number);
    says(alerts, number, result, now);
}

/// The time each due one is due at from `now` on, ringing it in vain `tries` times.
fn waits_in_vain(
    alerts: &mut Alerts,
    refusal: PushRefusal,
    mut now: Instant,
    tries: u64,
) -> Vec<u64> {
    let mut waits = Vec::new();
    for number in 1..=tries {
        hears(alerts, "a", number, Err(refusal), now);
        let at = alerts.next_deadline().expect("it is tried again");
        waits.push((at - now).as_secs());
        assert!(alerts.due(at - Duration::from_millis(1)).is_empty());
        let due = alerts.due(at);
        assert_eq!((due.len(), due[0].is_again), (1, true));
        assert!(alerts.ring(phone(1), TAG).is_some());
        now = at;
    }
    waits
}

#[test]
fn an_alert_apple_took_quiets_the_notification_and_rings_it_a_minute_later() {
    let start = Instant::now();
    let mut alerts = asked(start);
    assert!(alerts.is_asking() && !alerts.has_unasked());
    let answered = after(start, 1);
    let released = alerts.answered(7, |of| of == phone(1), answered);
    assert_eq!(told(&released), [(false, "a")]);
    assert_eq!(
        (released[0].phone, released[0].tag.as_str()),
        (phone(1), TAG)
    );
    assert!(!alerts.is_asking());
    assert_eq!(alerts.next_deadline(), Some(answered + AGAIN_AFTER));

    // The server took the one without a sound; the other is still to come.
    says(&mut alerts, 1, Ok(()), after(answered, 1));
    assert!(alerts.due(after(answered, 59)).is_empty());
    let due = alerts.due(answered + AGAIN_AFTER);
    let expected = Due {
        phone: phone(1),
        tag: TAG.into(),
        is_again: false,
    };
    assert_eq!(due, [expected]);
    let held = alerts.ring(phone(1), TAG).unwrap();
    assert_eq!(held.ringing(), &Ringing::Aloud("a".into()));
    assert!(alerts.has_out());
    hears(&mut alerts, "a", 2, Ok(()), after(answered, 61));
    assert!(!alerts.has(phone(1), TAG), "once, and no more");
    assert_eq!(alerts.next_deadline(), None);
}

#[test]
fn whatever_else_the_server_says_or_nothing_rings_at_once() {
    let start = Instant::now();
    let mut alerts = asked(start);
    let released = alerts.answered(7, |_| false, after(start, 1));
    assert_eq!(told(&released), [(true, "a")]);
    hears(&mut alerts, "a", 1, Ok(()), after(start, 2));
    assert!(!alerts.has(phone(1), TAG), "it is not rung again");

    let mut alerts = asked(start);
    assert!(alerts.overdue(after(start, 2)).is_empty());
    assert_eq!(alerts.next_deadline(), Some(start + ANSWER_WITHIN));
    let released = alerts.overdue(start + ANSWER_WITHIN);
    assert_eq!(told(&released), [(true, "a")]);
    // An answer that comes after all changes nothing any more.
    assert!(alerts.answered(7, |_| true, after(start, 4)).is_empty());

    let mut alerts = asked(start);
    assert!(
        alerts.answered(6, |_| true, after(start, 1)).is_empty(),
        "the answer to another submission"
    );
}

#[test]
fn what_no_alert_is_asked_for_rings_unless_it_came_after_the_reading() {
    let start = Instant::now();
    let mut alerts = Alerts::default();
    alerts.hold(phone(1), TAG.into(), chat(), "a".into(), start);
    alerts.hold(phone(2), TAG.into(), chat(), "b".into(), after(start, 1));
    assert!(alerts.has_unasked() && !alerts.is_asking());
    assert!(alerts.is_unasked(phone(1), TAG, "a"));
    assert!(!alerts.is_unasked(phone(1), TAG, "b"));
    let released = alerts.passed_over(start);
    assert_eq!(told(&released), [(true, "a")]);
    assert!(alerts.is_unasked(phone(2), TAG, "b"));
    alerts.asked(phone(2), TAG, 1, after(start, 2));
    assert!(alerts.passed_over(after(start, 2)).is_empty());
    assert_eq!(
        alerts.next_deadline(),
        Some(after(start, 2) + ANSWER_WITHIN),
        "the server has its time from when it was asked"
    );
}

#[test]
fn one_the_server_was_out_of_reach_for_is_tried_again_for_as_long_as_it_stands() {
    let start = Instant::now();
    let mut alerts = asked(start);
    assert_eq!(alerts.overdue(after(start, 3)).len(), 1);
    let away = PushRefusal::Unreachable;
    let waits = waits_in_vain(&mut alerts, away, after(start, 3), 20);
    assert_eq!(waits[..4], [30, 60, 120, 300]);
    assert!(waits[4..].iter().all(|wait| *wait == 300));
    hears(&mut alerts, "a", 21, Ok(()), after(start, 2000));
    assert!(!alerts.has(phone(1), TAG));

    for refusal in [
        PushRefusal::NotRegistered,
        PushRefusal::Gone,
        PushRefusal::Unavailable,
    ] {
        let mut alerts = asked(start);
        alerts.overdue(after(start, 3));
        hears(&mut alerts, "a", 1, Err(refusal), after(start, 4));
        assert!(!alerts.has(phone(1), TAG), "{refusal:?}: it takes none");
    }
}

/// The server was reached: five more, however many went nowhere in between.
#[test]
fn one_that_reaches_the_server_in_vain_is_tried_five_times_more() {
    let start = Instant::now();
    let tries = u64::try_from(TRIES_AGAIN).unwrap();
    for refusal in [
        PushRefusal::Failed,
        PushRefusal::RateLimited,
        PushRefusal::Other,
    ] {
        let mut alerts = Alerts::default();
        waits_in_vain(&mut alerts, refusal, start, tries);
        waits_in_vain(&mut alerts, PushRefusal::Unreachable, start, 10);
        // Nor does one count that no answer came to while the connection was lost.
        for number in 100..110 {
            goes(&mut alerts, "a", number);
            let lost = Err(PushRefusal::Other);
            alerts.went(phone(1), TAG, Some(number), lost, false, start);
        }
        assert!(alerts.has(phone(1), TAG), "{refusal:?}");
        hears(&mut alerts, "a", 200, Err(refusal), start);
        assert!(!alerts.has(phone(1), TAG), "{refusal:?}: it had its tries");
        assert_eq!(alerts.next_deadline(), None);
    }
}

/// The server is in reach again: only what it was not for goes now, neither what it refused nor
/// what is yet to have its minute.
#[test]
fn what_the_server_was_out_of_reach_for_goes_as_soon_as_it_is_not() {
    let start = Instant::now();
    let mut alerts = asked(start);
    assert_eq!(alerts.answered(7, |_| true, start).len(), 1);
    let refusals = [
        (2, PushRefusal::Failed, false),
        (3, PushRefusal::RateLimited, true),
        (4, PushRefusal::Unreachable, true),
        (5, PushRefusal::Other, false),
        (6, PushRefusal::Other, true),
    ];
    for (of, refusal, is_linked) in refusals {
        let sent = Sent {
            number: 1,
            made: 1,
            at: start,
        };
        alerts.rings_for(phone(of), TAG, chat(), "a".to_owned(), sent);
        alerts.went(phone(of), TAG, Some(1), Err(refusal), is_linked, start);
    }
    let soon = after(start, 10);
    assert!(alerts.due(soon).is_empty());
    alerts.try_now(soon);
    let due = |of| Due {
        phone: phone(of),
        tag: TAG.to_owned(),
        is_again: true,
    };
    assert_eq!(alerts.due(soon), [due(4), due(5)]);
    // One whose time was over by then is not put off by that.
    alerts.try_now(after(start, 20));
    assert_eq!(alerts.next_deadline(), Some(soon));
}

/// Whatever the server says of the activity, or nothing, no notification follows.
#[test]
fn what_only_the_activity_may_ring_for_is_over_with_the_servers_word() {
    let start = Instant::now();
    let only = |held: Held| held.with_ringing(Ringing::LiveOnly);
    let ends: [fn(&mut Alerts, Instant) -> Vec<Released>; 5] = [
        |alerts, now| alerts.answered(7, |_| true, now),
        |alerts, now| alerts.answered(7, |_| false, now),
        |alerts, now| alerts.overdue(after(now, 3)),
        |alerts, now| alerts.passed_over(now),
        |alerts, _| alerts.all(),
    ];
    for (nth, ends) in ends.into_iter().enumerate() {
        let mut alerts = Alerts::default();
        alerts.hold(phone(1), TAG.into(), only(chat()), "a".into(), start);
        alerts.hold(phone(1), TASK.into(), only(task()), "b".into(), start);
        assert!(alerts.take_changed() && alerts.has_unasked());
        // Another phone's, whose day is not over, goes on as ever.
        alerts.hold(phone(2), TAG.into(), chat(), "a".into(), start);
        if nth < 3 {
            for (of, tag) in [(1, TAG), (1, TASK), (2, TAG)] {
                alerts.asked(phone(of), tag, 7, start);
            }
        }
        let released = ends(&mut alerts, start);
        assert_eq!(told(&released), [(nth > 0, "a")], "{nth}");
        assert_eq!(released[0].phone, phone(2));
        assert!(!alerts.has(phone(1), TAG) && !alerts.has(phone(1), TASK));
        assert!(alerts.take_changed(), "it is owed to nobody");
    }
}

/// One the phone may have goes as the same one again, for half an hour from when it went first.
#[test]
fn one_the_phone_may_have_goes_as_the_same_one_again() {
    let start = Instant::now();
    let same = |alerts: &Alerts, about, seconds| {
        alerts.same_as(phone(1), TAG, about, after(start, seconds))
    };
    for (refusal, may_have_come) in [
        (PushRefusal::Failed, true),
        (PushRefusal::Other, true),
        (PushRefusal::RateLimited, false),
        (PushRefusal::Unreachable, false),
    ] {
        let mut alerts = Alerts::default();
        assert_eq!(same(&alerts, "a", 0), None);
        goes_as(&mut alerts, "a", 1, 700, start);
        assert_eq!(same(&alerts, "a", 0), None, "nothing is known of it yet");
        says(&mut alerts, 1, Err(refusal), start);
        let expected = may_have_come.then_some(700);
        assert_eq!(same(&alerts, "a", 30), expected, "{refusal:?}");
        assert_eq!(same(&alerts, "b", 30), None, "another card");
    }

    let mut alerts = Alerts::default();
    let failed = Err(PushRefusal::Failed);
    goes_as(&mut alerts, "a", 1, 700, start);
    says(&mut alerts, 1, failed, start);
    // Not later because it went again meanwhile.
    goes_as(&mut alerts, "a", 2, 700, after(start, 29 * 60));
    says(&mut alerts, 2, failed, after(start, 29 * 60));
    assert_eq!(same(&alerts, "a", 30 * 60 - 1), Some(700));
    assert_eq!(same(&alerts, "a", 30 * 60), None);
    goes_as(&mut alerts, "a", 3, 900, after(start, 34 * 60));
    says(&mut alerts, 3, failed, after(start, 34 * 60));
    assert_eq!(same(&alerts, "a", 39 * 60), Some(900));
}

/// Neither was the Live Activity asked first for this one, nor does the next question wait as long
/// as the last one did by then.
#[test]
fn one_that_rings_at_once_is_tried_again_and_each_question_anew() {
    let start = Instant::now();
    let mut alerts = Alerts::default();
    let failed = Err(PushRefusal::Failed);
    hears(&mut alerts, "a", 1, failed, start);
    assert_eq!(alerts.next_deadline(), Some(after(start, 30)));
    let waits = waits_in_vain(&mut alerts, PushRefusal::Failed, start, 3);
    assert_eq!(waits, [60, 120, 300]);
    hears(&mut alerts, "b", 4, failed, start);
    assert_eq!(alerts.next_deadline(), Some(after(start, 30)));
    hears(&mut alerts, "b", 5, Ok(()), start);
    assert!(!alerts.has(phone(1), TAG));
}

/// The one without a sound, or another one, may be on its way still as one goes to ring: only the
/// server's word on that one says whether the person was rung for.
#[test]
fn the_word_on_one_notification_is_not_taken_for_that_on_another() {
    let start = Instant::now();
    let words = [Ok(()), Err(PushRefusal::Failed)];
    let mut alerts = asked(start);
    let quiet = alerts.answered(7, |_| true, start);
    assert_eq!(told(&quiet), [(false, "a")]);
    // The computer is about to sleep.
    assert_eq!(told(&alerts.all()), [(true, "a")]);
    says(&mut alerts, 1, Ok(()), start);
    assert!(alerts.has_out(), "it is yet to be handed over");
    goes(&mut alerts, "a", 2);
    for word in words {
        says(&mut alerts, 1, word, start);
        assert!(alerts.has_out(), "{word:?}");
    }
    says(&mut alerts, 2, Err(PushRefusal::Failed), start);
    assert!(!alerts.has_out());
    assert_eq!(alerts.next_deadline(), Some(after(start, 30)));

    // The next question rings before anything is heard of the last one.
    goes(&mut alerts, "a", 3);
    goes(&mut alerts, "b", 4);
    for word in words {
        says(&mut alerts, 3, word, start);
        assert!(alerts.has_out(), "{word:?}");
    }
    says(&mut alerts, 4, Ok(()), start);
    assert!(!alerts.has(phone(1), TAG));
}

/// It is tried again as one the server did not take.
#[test]
fn one_that_could_not_go_is_tried_again() {
    let start = Instant::now();
    let mut alerts = asked(start);
    assert_eq!(alerts.overdue(after(start, 3)).len(), 1);
    let not_made = Err(PushRefusal::Unreachable);
    alerts.went(phone(1), TAG, None, not_made, true, start);
    assert_eq!(alerts.next_deadline(), Some(after(start, 30)));
}

#[test]
fn what_is_dealt_with_rings_no_more_but_a_tasks_question_may_come_back() {
    let start = Instant::now();
    let mut alerts = asked(start);
    alerts.hold(phone(1), TASK.into(), task(), "q".into(), start);
    alerts.settled(TAG, start);
    assert!(!alerts.has(phone(1), TAG) && alerts.has(phone(1), TASK));
    alerts.settled(TASK, start);
    assert!(!alerts.has_unasked());
    let due = alerts.due(start + SOON);
    assert_eq!((due.len(), due[0].tag.as_str()), (1, TASK));
    alerts.drop(phone(1), TASK);
    assert_eq!(alerts.next_deadline(), None);

    // A goal's own needs are told each time they come.
    let goal = crew(Subject::Goal("g1".to_owned()));
    alerts.hold(phone(1), TASK.into(), goal, "need:7".into(), start);
    alerts.settled(TASK, start);
    assert!(!alerts.has(phone(1), TASK));
}

#[test]
fn what_rings_for_another_thing_leaves_nothing_of_the_first() {
    let start = Instant::now();
    let mut alerts = asked(start);
    alerts.answered(7, |_| true, start);
    goes(&mut alerts, "b", 1);
    assert!(alerts.due(after(start, 600)).is_empty());
    let refused = Err(PushRefusal::Other);
    says(&mut alerts, 1, refused, after(start, 1));
    let held = alerts.ring(phone(1), TAG).unwrap();
    assert_eq!(held.ringing(), &Ringing::Aloud("b".into()));

    // The next question takes the place of the last one, whatever was yet to come of it.
    alerts.hold(phone(1), TAG.into(), chat(), "c".into(), after(start, 2));
    assert!(alerts.is_unasked(phone(1), TAG, "c") && !alerts.has_out());
}

#[test]
fn all_that_is_yet_to_ring_goes_at_once_and_one_put_off_keeps_its_place() {
    let start = Instant::now();
    let mut alerts = asked(start);
    alerts.answered(7, |_| true, start);
    alerts.hold(phone(2), TASK.into(), task(), "q".into(), start);
    alerts.put_off(phone(1), TAG, after(start, 90));
    assert!(alerts.due(after(start, 89)).is_empty());
    assert_eq!(alerts.due(after(start, 90)).len(), 1);
    let released = alerts.all();
    assert_eq!(told(&released), [(true, "a"), (true, "q")]);
    assert!(alerts.all().is_empty(), "they are on their way");
    alerts.forget(phone(1));
    assert!(!alerts.has(phone(1), TAG) && alerts.has(phone(2), TASK));
}

#[test]
fn what_of_the_crew_is_yet_to_ring_outlives_the_daemon() {
    let start = Instant::now();
    let goal = Subject::Goal("g1".to_owned());
    let mut alerts = asked(start);
    assert!(!alerts.take_changed(), "conversations end with the daemon");
    alerts.hold(phone(1), TASK.into(), task(), "question:q1".into(), start);
    alerts.hold(phone(2), "goal".into(), crew(goal), "need:7".into(), start);
    assert!(alerts.take_changed() && !alerts.take_changed());
    let before = Told::from([("g1".to_owned(), CrewGoalNeed::Landing)]);
    let mut told_to = before.clone();
    alerts.keep(&mut told_to);
    assert_eq!(told_to.len(), 3);

    let mut next = Alerts::default();
    let mut read = told_to.clone();
    next.restore(&mut read);
    assert_eq!(read, before, "what goals were told is as it was");
    // It rings once the pairings can be read, and is kept until then.
    assert_eq!(next.next_deadline(), None);
    next.keep(&mut read);
    assert_eq!(read, told_to);
    let tag_of = |of: PhoneId, subject: &Subject| match subject {
        Subject::Task(id) => (of == phone(1)).then(|| format!("tag of {id}")),
        _ => None,
    };
    next.take_up(tag_of, start);
    assert!(next.take_changed());
    let mut left = Told::new();
    next.keep(&mut left);
    assert_eq!(left.len(), 1, "the other phone is paired no more");
    assert!(next.has(phone(1), "tag of t1"));
    assert_eq!(next.next_deadline(), Some(start + SOON));
    let held = next.ring(phone(1), "tag of t1").unwrap();
    assert_eq!(held.ringing(), &Ringing::Aloud("question:q1".into()));
    assert!(
        matches!(held, Held::Crew(CrewPending { subject: Subject::Task(id), .. }) if id == "t1")
    );
}
