//! Two accounts that share a project's folder see the same conversations, and each has links of
//! its own: of a conversation it was never told of, an account goes by what the other was told.
//! What conversations may do with each other stays within one account.

use pretty_assertions::assert_eq;

use super::moving::{NAMED_LATE, OTHER, account, closed, lets_go, report};
use super::*;
use crate::conversations::Whose;

impl World {
    pub(super) async fn another_account(&self) -> InstanceId {
        let links = self.links();
        let made = links.call(|store| Ok(account(store, "Home")));
        made.await.expect("another account")
    }

    /// A saved conversation is gone on with in `instance`.
    pub(super) async fn takes_up(&self, instance: InstanceId, session: &str) -> Side {
        let live = self.runs_in(instance, Claude, resumed(session), None).await;
        self.up(live, session)
    }

    /// These are the conversations whose records its accounts have not.
    fn has_no_record_of(&self, sessions: &[&'static str]) {
        *self.unseen.lock().expect("whole") = Some(sessions.to_vec());
    }

    fn children_of(&self, parent: &Side) -> Vec<String> {
        let found = family::children(&self.service, &parent.live).into_iter();
        found.map(|(live, _)| live.chat().session).collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_account_was_never_told_goes_by_what_another_was() {
    let world = World::with_links(&[Claude]);
    let (here, elsewhere) = (world.account, world.another_account().await);
    world.link_in(elsewhere, CHILD, Some(PARENT)).await;
    let parent = world.takes_up(here, PARENT).await;
    let other = world.takes_up(here, OTHER).await;
    let child = world.takes_up(here, CHILD).await;
    world.is_under(CHILD, PARENT).await;
    assert_eq!(world.children_of(&parent), [CHILD]);
    world.reports(&child, "All green.");
    parent.takes("All green.").await;

    world.link_in(elsewhere, CHILD, Some(OTHER)).await;
    world.is_under(CHILD, OTHER).await;
    assert_eq!(world.children_of(&other), [CHILD]);
    assert!(world.children_of(&parent).is_empty());

    // Told itself, it follows the other account no longer.
    world.link(CHILD, Some(PARENT)).await;
    world.link_in(elsewhere, CHILD, None).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(world.whose(CHILD), Whose::Of(PARENT.to_owned()));
    assert_eq!(world.children_of(&parent), [CHILD]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_reaches_none_in_another_account() {
    let world = World::with_links(&[Claude]);
    let (here, elsewhere) = (world.account, world.another_account().await);
    let theirs = world.takes_up(elsewhere, PARENT).await;
    let child = world.takes_up(here, CHILD).await;
    world.link_in(elsewhere, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;

    assert!(world.children_of(&theirs).is_empty());
    let told = world.sends(&theirs, "c-1", CHILD, "Check the docs").await;
    assert_eq!(told.decision, Decision::Deny, "{told:?}");
    world.reports(&child, "All green.");
    tokio::time::sleep(A_WHILE).await;
    assert!(world.waiting(&child).is_empty());
    assert!(theirs.script.sent("fill_prompt").is_empty());

    // The one of this account that is open here does.
    let parent = world.takes_up(here, OTHER).await;
    world.link_in(elsewhere, CHILD, Some(OTHER)).await;
    world.is_under(CHILD, OTHER).await;
    let told = world.sends(&parent, "c-1", CHILD, "Check the docs").await;
    assert_eq!(told.decision, Decision::Allow, "{told:?}");
}

/// Neither the id of the one above is told then, nor does its start say more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn under_one_the_account_cannot_see_it_is_nobodys() {
    let world = World::with_links(&[Claude]);
    let elsewhere = world.another_account().await;
    world.link_in(elsewhere, CHILD, Some(PARENT)).await;
    world.link_in(elsewhere, PARENT, Some(OTHER)).await;
    let placed = async || {
        let mut config = RunnerConfig::new(resumed(CHILD), LaunchChoice::default());
        config.parent = Some(OTHER_CHILD.to_owned());
        config.is_sub_session = true;
        hear_others(&world.service, world.account, CHILD).await;
        place_start(&world.service, world.account, &mut config);
        assert_eq!(config.is_sub_session, config.parent.is_some());
        config.parent
    };
    *world.unseen.lock().expect("whole") = None;
    assert_eq!(placed().await.as_deref(), Some(OTHER_CHILD), "as it said");
    assert_eq!(world.whose(CHILD), Whose::Unheard, "none could be read");
    world.has_no_record_of(&[PARENT]);
    assert_eq!(placed().await, None);
    assert_eq!(world.whose(CHILD), Whose::Nobodys);
    world.has_no_record_of(&[OTHER]);
    assert_eq!(placed().await.as_deref(), Some(PARENT));
    assert_eq!(world.whose(PARENT), Whose::Nobodys);
    world.has_no_record_of(&[]);
    assert_eq!(placed().await.as_deref(), Some(PARENT));
    assert_eq!(world.whose(PARENT), Whose::Of(OTHER.to_owned()));
}

/// What the account went by of the one above, when that was open last, may be out of date.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn those_above_are_heard_of_first() {
    let world = World::with_links(&[Claude]);
    let elsewhere = world.another_account().await;
    let hears = async |session| hear_others(&world.service, world.account, session).await;
    world.link_in(elsewhere, PARENT, Some(CHILD)).await;
    hears(PARENT).await;
    assert_eq!(world.whose(PARENT), Whose::Of(CHILD.to_owned()));

    world.link_in(elsewhere, PARENT, None).await;
    world.link_in(elsewhere, CHILD, Some(PARENT)).await;
    hears(CHILD).await;
    assert_eq!(world.whose(CHILD), Whose::Of(PARENT.to_owned()));
    assert_eq!(world.whose(PARENT), Whose::Nobodys);
}

/// The records are many, and asked about for as long as anything runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn while_it_runs_the_records_are_looked_through_now_and_then() {
    const TICK: Duration = Duration::from_millis(40);
    let world = World::with_links(&[Claude]);
    world.service.set_timing(PATIENCE, TICK);
    let elsewhere = world.another_account().await;
    world.link_in(elsewhere, CHILD, Some(PARENT)).await;
    world.has_no_record_of(&[PARENT]);
    let began = Instant::now();
    let _child = world.takes_up(world.account, CHILD).await;
    let is_nobodys = || (world.whose(CHILD) == Whose::Nobodys).then_some(());
    until("the first look", is_nobodys).await;
    tokio::time::sleep(A_WHILE).await;
    let looks = u128::from(world.looks.load(Ordering::Relaxed));
    let most = began.elapsed().as_millis() / (TICK * 10).as_millis() + 1;
    assert!(looks <= most, "{looks} looks, not {most}");

    // It has come since.
    world.has_no_record_of(&[]);
    world.is_under(CHILD, PARENT).await;
}

/// They are as it comes up, and as another account is told something new.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_clear_ended_is_found_as_that_while_the_records_are_looked_through() {
    for looks in [1, 2] {
        let world = World::with_links(&[Claude]);
        let elsewhere = world.another_account().await;
        world.link_in(elsewhere, CHILD, Some(PARENT)).await;
        let mut looking = world.looking.lock().await;
        let child = world.takes_up(world.account, CHILD).await;
        let mut above = PARENT;
        if looks == 2 {
            drop(looking);
            world.is_under(CHILD, PARENT).await;
            looking = world.looking.lock().await;
            above = OTHER_CHILD;
            world.link_in(elsewhere, CHILD, Some(above)).await;
        }
        let is_looked = || (world.looks.load(Ordering::Relaxed) == looks).then_some(());
        until("a look", is_looked).await;
        world.clears(&child, OTHER).await;
        drop(looking);
        world.is_under(OTHER, above).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn for_a_whole_list_the_records_are_looked_through_once() {
    let world = World::with_links(&[Claude]);
    let elsewhere = world.another_account().await;
    for (session, parent) in [(CHILD, PARENT), (OTHER_CHILD, OTHER)] {
        world.link_in(elsewhere, session, Some(parent)).await;
    }
    world.has_no_record_of(&[OTHER]);
    let open = world.takes_up(world.account, PARENT).await.live.chat();
    let listed = world.service.live_list(open.instance).remove(0);
    let mut recent = [CHILD, OTHER_CHILD, OTHER].map(|session| {
        let mut entry = listed.clone();
        session.clone_into(&mut entry.chat.session);
        entry
    });
    let before = world.looks.load(Ordering::Relaxed);
    place_recent(&world.service, &mut recent).await;
    let parents = recent.map(|entry| entry.parent);
    assert_eq!(parents, [Some(PARENT.to_owned()), None, None]);
    assert_eq!(world.looks.load(Ordering::Relaxed) - before, 1);
}

/// It is open in another account as the person says that the two go on, or is opened there then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_held_for_one_does_not_go_to_it_in_another_account() {
    let cases = NAMED_LATE.map(|agent| [true, false].map(|is_open| (agent, is_open)));
    for (agent, is_open) in cases.into_iter().flatten() {
        let world = World::with_links(&Provider::ALL);
        let elsewhere = world.another_account().await;
        let parent = world.open(Claude, PARENT, None).await;
        let card = closed(&world, &parent, agent).await;
        let opens = async || {
            let live = world.runs_in(elsewhere, agent, resumed(CHILD), None).await;
            world.up(live, CHILD)
        };
        let mut theirs = None;
        if is_open {
            theirs = Some(opens().await);
        }
        lets_go(&world, &parent, &card).await;
        let theirs = match theirs {
            Some(theirs) => theirs,
            None => opens().await,
        };
        tokio::time::sleep(A_WHILE).await;
        assert!(theirs.script.sent("fill_prompt").is_empty(), "{is_open}");
        assert_eq!(world.holds(PARENT), 1);

        world.puts_away(&theirs).await;
        let child = world.opens_again(agent, CHILD).await;
        child.takes("the eleventh").await;
    }
}

/// What is kept of a conversation is that of the account that runs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_kept_for_one_that_runs_in_another_account_is_left_alone() {
    let world = World::with_links(&[Claude]);
    let elsewhere = world.another_account().await;
    let theirs = world.takes_up(elsewhere, OTHER).await;
    let parent = world.takes_up(world.account, PARENT).await;
    let child = world.open(Claude, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    child.is_told_by_the_person(world.rules(), "Go on").await;
    world.moves(&child, OTHER).await;
    world.says_last(&child, "All green.").await;
    // Here nobody but the one it was under listens.
    parent.takes("All green.").await;
    assert!(world.kept_for(OTHER).is_empty());

    theirs.is_busy().await;
    let waits = [report(CHILD, "What it said there.")];
    let [parcel] = waits.clone();
    assert!(delivery::post(world.rules(), &theirs.live, parcel));
    world.moves(&child, PARENT).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(world.waiting(&theirs), waits);
    assert_eq!(world.kept_for(OTHER), waits);
    assert!(world.waiting(&parent).is_empty());
}
