//! A conversation that goes on in a copy for another account (`chat::account_copy`) is the one it
//! was to those it works with: they know it by the id it had, and what is kept goes along once.

use std::slice;

use cm_store::NewConversationCopy;
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::moving::{OTHER, lets_go, report};
use super::*;
use crate::chat::account_copy::AccountCopy;
use crate::chat::sub_sessions::handed_over;

/// A copy made of the last one.
const LAST_CHILD: &str = "4f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

impl World {
    /// All that `account` keeps of `original` went along to `copy`.
    async fn is_copied_in(&self, account: InstanceId, original: &str, copy: &str) {
        let made = NewConversationCopy {
            session: copy.to_owned(),
            copied_from: original.to_owned(),
            cwd: None,
            title: None,
            is_title_custom: false,
            made_title: None,
        };
        let links = self.links();
        let written =
            links.call(move |store| store.copy_conversation(account, &made, Timestamp::now()));
        assert!(written.await.expect("it is kept"));
        handed_over(&self.service, account, original, copy).await;
    }

    /// The sub-sessions that something is kept of for the conversation in `session`.
    fn stands_with(&self, session: &str) -> Vec<String> {
        let (_, pairs) = self.kept();
        pairs::load(&pairs, session).into_keys().collect()
    }

    fn waits_for(&self, session: &str) -> Vec<Parcel> {
        let (folder, _) = self.kept();
        outbox::load(&folder, session)
    }
}

impl Side {
    /// It goes on in `copy`, which the account has yet to be told of.
    async fn goes_on_in(&self, copy: &str) {
        let made = AccountCopy {
            from: self.live.chat().session,
            session: copy.to_owned(),
            made_title: None,
        };
        self.live.host.lock().handing_over.push(made);
        self.clears_into(copy).await;
    }

    /// It goes on in `session`, as after a `/clear`.
    async fn clears_into(&self, session: &str) {
        let turn =
            json!({"kind": "turn_start", "turn": format!("in-{session}"), "session": session});
        self.script.line(event(turn));
        let is_there = || (self.live.chat().session == session).then_some(());
        until("the session it goes on in", is_there).await;
    }

    /// Its Claude Code ends, its tab staying: no news to the one above.
    async fn ends(&self) {
        self.script.account_stopping();
        let has_ended = || {
            let status = self.live.runner.status();
            let ended = status.borrow().ended.is_some();
            ended.then_some(())
        };
        until("its end", has_ended).await;
    }
}

/// Nothing runs the copy as it takes the original's place: how the two stand is not looked for
/// under an id that the one above never hears.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn how_it_stands_with_the_one_above_stays_by_the_id_it_had() {
    let world = World::with_links(&[Claude, Codex]);
    let parent = world.open(Codex, PARENT, None).await;
    let child = world.opens_again(Claude, CHILD).await;
    world.is_under(CHILD, PARENT).await;
    world.after_ten(&parent, &child).await;
    assert_eq!(world.stands_with(PARENT), [CHILD]);
    child.script.account_stopping();
    world.puts_away(&child).await;

    world.is_copied_in(world.account, CHILD, OTHER_CHILD).await;
    world.is_under(OTHER_CHILD, PARENT).await;
    assert_eq!(world.stands_with(PARENT), [CHILD]);
}

/// What waits is kept once for all accounts: that of a conversation that runs is its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_for_an_original_that_runs_in_another_account_stays() {
    let world = World::with_links(&[Claude]);
    let elsewhere = world.another_account().await;
    let runs = world.takes_up(elsewhere, PARENT).await;
    let waits = Parcel::Message {
        text: "And the logout?".to_owned(),
    };
    runs.is_busy().await;
    assert!(delivery::post(world.rules(), &runs.live, waits.clone()));
    assert_eq!(world.waits_for(PARENT), slice::from_ref(&waits));

    world.is_copied_in(world.account, PARENT, CHILD).await;
    assert_eq!(world.waits_for(PARENT), slice::from_ref(&waits));
    assert!(world.waits_for(CHILD).is_empty());

    runs.ends().await;
    handed_over(&world.service, world.account, PARENT, CHILD).await;
    assert_eq!(world.waits_for(CHILD), [waits]);
}

/// It is copied here while the account has yet to hear of the copy made in another before, which
/// runs there still.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_for_the_first_of_three_goes_into_the_last_that_runs() {
    let world = World::with_links(&[Claude]);
    let elsewhere = world.another_account().await;
    let _between = world.takes_up(elsewhere, CHILD).await;
    let (folder, _) = world.kept();
    let waits = Parcel::Message {
        text: "And the logout?".to_owned(),
    };
    outbox::save(&folder, PARENT, slice::from_ref(&waits));
    let runs = world.takes_up(world.account, CHILD).await;
    runs.goes_on_in(OTHER_CHILD).await;
    for (original, copy) in [(PARENT, CHILD), (CHILD, OTHER_CHILD)] {
        world.is_copied_in(world.account, original, copy).await;
        assert_eq!(world.waiting(&runs), slice::from_ref(&waits));
    }
    assert_eq!(world.waits_for(OTHER_CHILD), [waits]);
}

/// The original may be opened again before all else goes along.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_is_the_copys_as_soon_as_the_conversation_is_in_it() {
    let world = World::with_links(&[Claude]);
    let (folder, _) = world.kept();
    let waits = Parcel::Message {
        text: "And the logout?".to_owned(),
    };
    outbox::save(&folder, PARENT, slice::from_ref(&waits));
    let runs = world.takes_up(world.account, PARENT).await;
    runs.goes_on_in(CHILD).await;
    let is_kept = || (world.waits_for(CHILD) == slice::from_ref(&waits)).then_some(());
    until("what waits", is_kept).await;
    assert!(world.waits_for(PARENT).is_empty());
}

/// The person puts it under another conversation than the one that knows both by one id.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_original_that_is_put_elsewhere_takes_nothing_of_its_copy_along() {
    let world = World::with_links(&[Claude, Codex]);
    let parent = world.open(Codex, PARENT, None).await;
    let other = world.open(Claude, OTHER, None).await;
    let copy = world.opens_again(Claude, CHILD).await;
    world.is_under(CHILD, PARENT).await;
    copy.goes_on_in(OTHER_CHILD).await;
    world.is_copied_in(world.account, CHILD, OTHER_CHILD).await;
    let original = world.opens_again(Claude, CHILD).await;
    world.after_ten(&parent, &copy).await;
    assert_eq!(world.goes(&parent, &copy, "And the logout?"), Fate::Held);
    world.reports(&copy, "CI is green.");

    world.moves(&original, OTHER).await;
    let (_, kept) = world.kept();
    let pairs = pairs::load(&kept, PARENT);
    assert_eq!(pairs[CHILD].held.len(), 2, "{pairs:?}");
    assert!(world.waiting(&other).is_empty());
    assert!(world.waiting(&original).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_of_a_closed_copy_stays_when_its_original_is_put_elsewhere() {
    for is_open in [false, true] {
        let world = World::with_links(&[Claude]);
        let parent = world.open(Claude, PARENT, None).await;
        let other = world.open(Claude, OTHER, None).await;
        let copy = world.opens_again(Claude, CHILD).await;
        world.is_under(CHILD, PARENT).await;
        copy.goes_on_in(OTHER_CHILD).await;
        world.is_copied_in(world.account, CHILD, OTHER_CHILD).await;
        parent.is_busy().await;
        world.reports(&copy, "CI is green.");
        copy.ends().await;
        world.puts_away(&copy).await;

        if is_open {
            let original = world.opens_again(Claude, CHILD).await;
            world.moves(&original, OTHER).await;
        } else {
            world.link(CHILD, Some(OTHER)).await;
        }
        tokio::time::sleep(A_WHILE).await;
        let waits = world.waiting(&parent);
        assert_eq!(waits, [report(CHILD, "CI is green.")], "{is_open}");
        assert!(other.script.sent("fill_prompt").is_empty());
    }
}

/// The copy it was in before is its own past, though the links have that where it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_of_one_that_was_copied_twice_goes_along_with_it() {
    for is_open in [true, false] {
        let world = World::with_links(&[Claude]);
        let parent = world.open(Claude, PARENT, None).await;
        let child = world.opens_again(Claude, CHILD).await;
        world.is_under(CHILD, PARENT).await;
        for (original, copy) in [(CHILD, OTHER_CHILD), (OTHER_CHILD, LAST_CHILD)] {
            child.goes_on_in(copy).await;
            world.is_copied_in(world.account, original, copy).await;
        }
        parent.is_busy().await;
        world.reports(&child, "CI is green.");
        assert_eq!(world.waiting(&parent), [report(CHILD, "CI is green.")]);

        let mut other = None;
        if is_open {
            other = Some(world.open(Claude, OTHER, None).await);
        }
        world.moves(&child, OTHER).await;
        let other = match other {
            Some(other) => other,
            None => world.open(Claude, OTHER, None).await,
        };
        other.takes("CI is green.").await;
        assert!(world.waiting(&parent).is_empty(), "{is_open}");
    }
}

/// No copy: what went on from it after a `/clear` goes by its id all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_of_a_cleared_one_stays_when_the_one_before_is_put_elsewhere() {
    let world = World::with_links(&[Claude]);
    let parent = world.open(Claude, PARENT, None).await;
    let other = world.open(Claude, OTHER, None).await;
    let child = world.opens_again(Claude, CHILD).await;
    world.is_under(CHILD, PARENT).await;
    child.clears_into(OTHER_CHILD).await;
    world.is_under(OTHER_CHILD, PARENT).await;
    let before = world.opens_again(Claude, CHILD).await;
    parent.is_busy().await;
    world.reports(&child, "CI is green.");

    world.moves(&before, OTHER).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(world.waiting(&parent), [report(CHILD, "CI is green.")]);
    assert!(other.script.sent("fill_prompt").is_empty());
}

/// Its turn ended, and it went on before the one above was told: it is not left behind itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_on_its_way_as_its_conversation_goes_on_is_heard() {
    let world = World::with_links(&[Claude]);
    let parent = world.open(Claude, PARENT, None).await;
    let child = world.opens_again(Claude, CHILD).await;
    world.is_under(CHILD, PARENT).await;
    parent.is_busy().await;
    let as_it_ended = child.live.runner.status().borrow().clone();
    child.clears_into(OTHER_CHILD).await;

    let Parcel::Report { report: its } = report(CHILD, "CI is green.") else {
        unreachable!("a report");
    };
    let heard_by = Some(PARENT.to_owned());
    delivery::post_to_parent(world.rules(), &child.live, &as_it_ended, its, heard_by);
    assert_eq!(world.waiting(&parent), [report(CHILD, "CI is green.")]);
}

/// The person says that the two go on while only the original is open, under another one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_held_for_a_closed_copy_does_not_go_to_its_original() {
    let world = World::with_links(&[Claude, Codex]);
    let parent = world.open(Codex, PARENT, None).await;
    let _other = world.open(Claude, OTHER, None).await;
    let copy = world.opens_again(Claude, CHILD).await;
    world.is_under(CHILD, PARENT).await;
    copy.goes_on_in(OTHER_CHILD).await;
    world.is_copied_in(world.account, CHILD, OTHER_CHILD).await;
    world.after_ten(&parent, &copy).await;
    assert_eq!(world.goes(&parent, &copy, "the eleventh"), Fate::Held);
    let card = world.card_in(&parent).await;
    copy.ends().await;
    world.puts_away(&copy).await;
    world.link(CHILD, Some(OTHER)).await;
    let original = world.opens_again(Claude, CHILD).await;

    lets_go(&world, &parent, &card).await;
    tokio::time::sleep(A_WHILE).await;
    assert!(original.script.sent("fill_prompt").is_empty());
    assert_eq!(world.holds(PARENT), 1);

    let mut config = RunnerConfig::new(resumed(OTHER_CHILD), LaunchChoice::default());
    config.chain = vec![CHILD.to_owned()];
    let live = world.runs_with(world.account, config).await;
    let copy = world.up(live, OTHER_CHILD);
    copy.takes("the eleventh").await;
    assert_eq!(world.holds(PARENT), 0);
}

/// Both go by one id to the one above, which hears the copy for as long as that runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_original_that_is_opened_again_counts_once_the_copy_ended() {
    let world = World::with_links(&[Claude]);
    let parent = world.open(Claude, PARENT, None).await;
    let copy = world.opens_again(Claude, CHILD).await;
    world.is_under(CHILD, PARENT).await;
    copy.goes_on_in(OTHER_CHILD).await;
    let original = world.opens_again(Claude, CHILD).await;
    let children = || {
        let found = family::children(&world.service, &parent.live).into_iter();
        found
            .map(|(live, _)| live.chat().session)
            .collect::<Vec<_>>()
    };
    world.reports(&original, "CI is red.");
    assert!(world.waiting(&parent).is_empty());
    assert_eq!(children(), [OTHER_CHILD]);

    copy.ends().await;
    assert_eq!(children(), [CHILD]);
    world.reports(&original, "CI is green.");
    let waiting = world.waiting(&parent);
    assert!(
        matches!(&waiting[..], [Parcel::Report { report }] if report.reply == "CI is green."),
        "{waiting:?}"
    );
}
