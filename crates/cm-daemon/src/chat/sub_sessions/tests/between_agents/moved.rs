//! A sub-session put under another conversation: what the one it was under has yet to hear of it
//! reaches the one it is under now, once, whichever of them are open.

use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::moving::{OTHER, message, report};
use super::*;
use crate::chat::service::ChatChange;
use crate::chat::sub_sessions::pairs::{Pair, Pairs};

impl World {
    /// What is kept for the conversation `session`.
    pub(super) fn kept_for(&self, session: &str) -> Vec<Parcel> {
        outbox::load(&self.kept().0, session)
    }

    /// `child` is put under `parent`, and the rules have seen to it: only then is it told where it
    /// is now.
    pub(super) async fn moves(&self, child: &Side, parent: &str) {
        let (mut told, chat) = (self.service.subscribe(), child.live.chat());
        self.link(&chat.session, Some(parent)).await;
        let is_told = async {
            loop {
                if let Ok(ChatChange::Listed(entry)) = told.recv().await
                    && entry.chat == chat
                    && entry.parent.as_deref() == Some(parent)
                {
                    return;
                }
            }
        };
        let told = tokio::time::timeout(PATIENCE, is_told).await;
        told.expect("where it is, in time");
    }

    fn is_going_into(&self, side: &Side, is_going: bool) {
        let mut state = self.rules().lock();
        let outbox = state.outboxes.get_mut(&side.live.host.id);
        outbox.expect("what waits").is_going = is_going;
    }

    /// `side` ends the turn it is at with `reply`: whoever hears of it has heard then.
    pub(super) async fn says_last(&self, side: &Side, reply: &str) {
        side.ends_its_turn(reply);
        let told = || {
            let mut state = self.rules().lock();
            let followed = state.follow(&side.live);
            (!followed.is_at_work).then(|| followed.reporting.take())
        };
        if let Some(told) = until("the end of its turn", told).await {
            told.await.expect("it is told");
        }
    }
}

fn replies(parcels: &[Parcel]) -> Vec<&str> {
    let of_reports = parcels.iter().filter_map(|parcel| match parcel {
        Parcel::Report { report } => Some(&*report.reply),
        Parcel::Message { .. } => None,
    });
    of_reports.collect()
}

fn at(second: i64) -> Option<Timestamp> {
    Some(Timestamp::from_second(second).expect("a time"))
}

/// Nobody may ever open the one it was under again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_at_a_closed_one_goes_along() {
    for agent in Provider::ALL {
        let world = World::with_links(&Provider::ALL);
        let (folder, kept) = world.kept();
        // Known before it is opened, and by nothing else.
        world.link(CHILD, Some(PARENT)).await;
        let other = world.open(Claude, OTHER, None).await;
        let child = world.open(agent, CHILD, Some(PARENT)).await;
        let of_another = report(OTHER_CHILD, "Not of this one.");
        let waits = [report(CHILD, "All green."), of_another.clone()];
        outbox::save(&folder, PARENT, &waits);
        let held = Pair {
            count: 10,
            held: vec![message("Check the docs")],
            ..Pair::default()
        };
        if agent != Claude {
            let pairs = Pairs::from([(CHILD.to_owned(), held)]);
            pairs::save(&kept, PARENT, &pairs);
        }

        world.link(CHILD, Some(OTHER)).await;
        other.takes("All green.").await;
        assert_eq!(world.kept_for(PARENT), [of_another]);
        assert!(pairs::load(&kept, PARENT).is_empty());
        if agent != Claude {
            child.takes("Check the docs").await;
        }
    }
}

/// Nobody tells of the moves of one that does not run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_of_a_closed_one_goes_along() {
    let world = World::with_links(&[Claude]);
    let parent = world.open(Claude, PARENT, None).await;
    let other = world.open(Claude, OTHER, None).await;
    let child = world.open(Claude, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    parent.is_busy().await;
    world.reports(&child, "All green.");
    world.puts_away(&child).await;
    assert_eq!(world.waiting(&parent), [report(CHILD, "All green.")]);

    world.link(CHILD, Some(OTHER)).await;
    other.takes("All green.").await;
    assert!(world.waiting(&parent).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_on_its_way_in_goes_on_only_if_it_did_not_get_there() {
    let world = World::with_links(&[Claude]);
    let parent = world.open(Claude, PARENT, None).await;
    let other = world.open(Claude, OTHER, None).await;
    let child = world.open(Claude, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    parent.is_busy().await;
    world.reports(&child, "All green.");
    world.is_going_into(&parent, true);
    world.moves(&child, OTHER).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(world.waiting(&parent), [report(CHILD, "All green.")]);
    assert!(other.script.sent("fill_prompt").is_empty());

    world.is_going_into(&parent, false);
    other.takes("All green.").await;
    assert!(world.waiting(&parent).is_empty());
}

/// That the switch it was asked for failed is said once: with the newer one then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn of_two_reports_that_meet_the_newer_counts() {
    for agent in Provider::ALL {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(Claude, PARENT, None).await;
        let other = world.open(Claude, OTHER, None).await;
        let child = world.open(agent, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;
        parent.is_busy().await;
        other.is_busy().await;
        world.reports_at(&child, "The older.", at(1));
        let why = "It could not be switched.";
        delivery::change(world.rules(), &parent.live, |parcels| {
            for parcel in parcels {
                if let Parcel::Report { report } = parcel {
                    report.switch = Some(why.to_owned());
                }
            }
            true
        });
        world.is_going_into(&parent, true);
        world.moves(&child, OTHER).await;
        world.reports_at(&child, "The newer.", at(2));
        world.is_going_into(&parent, false);

        let switch = || {
            let mut waits = world.waiting(&other).into_iter();
            waits.find_map(|parcel| match parcel {
                Parcel::Report { report } => report.switch,
                Parcel::Message { .. } => None,
            })
        };
        assert_eq!(until("what the older had to say", switch).await, why);
        let waits = world.waiting(&other);
        assert_eq!(replies(&waits), ["The newer."]);
        assert!(world.waiting(&parent).is_empty());
    }
}

/// One kept by an app that noted no time is the older; of two that cannot be told apart, the one
/// that comes now stays. With another agent the first is held for the person's word.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn of_two_that_meet_late_that_of_the_later_turn_counts() {
    let cases = [
        (at(1), at(2), "comes"),
        (at(2), at(1), "waits"),
        (at(1), at(1), "comes"),
        (None, None, "comes"),
        (None, at(1), "comes"),
        (at(1), None, "waits"),
    ];
    for (agent, (waits_at, comes_at, stays)) in Provider::ALL
        .into_iter()
        .flat_map(|agent| cases.map(|case| (agent, case)))
    {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(Claude, PARENT, None).await;
        let child = world.open(agent, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;
        if agent == Claude {
            parent.is_busy().await;
        } else {
            world.after_ten(&parent, &child).await;
        }
        world.reports_at(&child, "waits", waits_at);
        let comes = Report {
            id: CHILD.to_owned(),
            title: "Login".to_owned(),
            outcome: TurnOutcome::Answer,
            reply: "comes".to_owned(),
            switch: None,
            agent: None,
            at: comes_at,
        };
        let (rules, known) = (world.rules(), exchanges::Known::of(&child.live));
        let turn = rules.keep_in_turn();
        assert!(exchanges::report_late(
            rules,
            &turn,
            &parent.live,
            known,
            comes
        ));
        drop(turn);
        let mut waits = world.waiting(&parent);
        if agent != Claude {
            assert!(waits.is_empty(), "{waits:?}");
            waits = pairs::load(&world.kept().1, PARENT)[CHILD].held.clone();
        }
        assert_eq!(replies(&waits), [stays], "{waits_at:?}, {comes_at:?}");
    }
}

/// Put under a closed one by mistake, and back where it was: what it said meanwhile is newer than
/// what still waits there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_it_said_under_a_closed_one_is_newer_than_what_waits_where_it_goes_back_to() {
    for agent in Provider::ALL {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(Claude, PARENT, None).await;
        let child = world.open(agent, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;
        parent.is_busy().await;
        child.is_told_by_the_person(world.rules(), "Go on").await;
        world.says_last(&child, "The older.").await;
        assert_eq!(replies(&world.waiting(&parent)), ["The older."]);

        child.is_told_by_the_person(world.rules(), "And now?").await;
        world.moves(&child, OTHER).await;
        world.says_last(&child, "The newer.").await;
        assert_eq!(replies(&world.kept_for(OTHER)), ["The newer."]);

        world.moves(&child, PARENT).await;
        assert_eq!(replies(&world.waiting(&parent)), ["The newer."]);
        assert!(world.kept_for(OTHER).is_empty());
    }
}

/// What a closed one was left with before that is the older.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_closed_one_was_left_with_is_older_than_what_waits_where_it_goes_back_to() {
    let world = World::with_links(&[Claude]);
    let (folder, _) = world.kept();
    outbox::save(&folder, OTHER, &[report(CHILD, "The older.")]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.open(Claude, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    parent.is_busy().await;
    child.is_told_by_the_person(world.rules(), "Go on").await;
    world.says_last(&child, "The newer.").await;

    world.moves(&child, OTHER).await;
    world.moves(&child, PARENT).await;
    assert_eq!(replies(&world.waiting(&parent)), ["The newer."]);
    assert!(world.kept_for(OTHER).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn where_the_other_has_no_room_it_stays_until_there_is() {
    let world = World::with_links(&[Claude]);
    let parent = world.open(Claude, PARENT, None).await;
    let other = world.open(Claude, OTHER, None).await;
    let child = world.open(Claude, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    parent.is_busy().await;
    other.is_busy().await;
    for nth in 0..outbox::MAX_PARCELS {
        let has_room = delivery::post(world.rules(), &other.live, message(&nth.to_string()));
        assert!(has_room, "{nth}");
    }
    world.reports(&child, "All green.");
    world.moves(&child, OTHER).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(world.waiting(&parent), [report(CHILD, "All green.")]);

    world.all_went_in(&other);
    world
        .is_waiting(&other, &[report(CHILD, "All green.")])
        .await;
    assert!(world.waiting(&parent).is_empty());
}

/// What was said while somebody listened is kept for the one it is under by now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_ended_before_the_move_is_kept_for_a_closed_one() {
    let world = World::with_links(&[Claude]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.open(Claude, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    // The report before this one has yet to arrive.
    let (arrives, arrived) = tokio::sync::oneshot::channel::<()>();
    let before = tokio::spawn(async move { drop(arrived.await) });
    world.rules().lock().follow(&child.live).reporting = Some(before);
    child.is_told_by_the_person(world.rules(), "Go on").await;
    child.ends_its_turn("All green.");
    let is_over = || (!world.rules().lock().follow(&child.live).is_at_work).then_some(());
    until("the end of its turn", is_over).await;
    world.moves(&child, OTHER).await;
    arrives.send(()).expect("it is waited for");
    let is_kept = || (replies(&world.kept_for(OTHER)) == ["All green."]).then_some(());
    until("the report", is_kept).await;

    let other = world.open(Claude, OTHER, None).await;
    other.takes("All green.").await;
    assert!(parent.script.sent("fill_prompt").is_empty());
}

/// The end of a turn may be read before the change of the links that came first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_ends_right_after_the_move_is_kept_for_a_closed_one() {
    let world = World::with_links(&[Claude]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.open(Claude, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    child.is_told_by_the_person(world.rules(), "Go on").await;
    world.moves(&child, OTHER).await;
    tokio::time::sleep(A_WHILE).await;
    {
        // As if nobody had seen to it yet.
        let mut state = world.rules().lock();
        let followed = state.follow(&child.live);
        followed.under = Some(PARENT.to_owned());
        followed.awaited_by = None;
    }
    world.says_last(&child, "All green.").await;
    assert_eq!(replies(&world.kept_for(OTHER)), ["All green."]);
    assert!(world.waiting(&parent).is_empty());
}

/// Opened days later, it would be told of what the person read long ago.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_nobody_listened_to_is_kept_for_none() {
    let world = World::with_links(&[Claude]);
    let child = world.open(Claude, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    child.is_told_by_the_person(world.rules(), "Go on").await;
    world.moves(&child, OTHER).await;
    world.says_last(&child, "All green.").await;
    for session in [PARENT, OTHER] {
        assert!(world.kept_for(session).is_empty());
    }
}
