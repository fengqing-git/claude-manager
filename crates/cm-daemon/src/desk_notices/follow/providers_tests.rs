use std::time::Duration;

use cm_chat_proto::{ChatRef, ProviderTrouble};
use cm_proto::{
    CodexSetup, CodexSignIn, CodexStatus, CrewProblem, DeskNoticeBody, DeskNoticePlace,
    DeskNoticeSource, DeskNotices, Event, InstanceStatus, InstanceView, ProviderSetup, Removed,
    StatusChanged, TeamMemberRef,
};

use super::super::accounts;
use super::super::testing::{Watched, ids, last_left, only};
use super::*;
use crate::desk_notices::chats::failed;
use crate::desk_notices::crew::trouble;
use crate::desk_notices::samples::{self, at, chat, instance};

const AGY: Provider = Provider::Antigravity;
const SIX: Duration = Duration::from_secs(6);
const SAID: &str = "zoe@example.com was suspended, see https://example.com/appeal";

fn signed_in() -> ProviderSignIn {
    ProviderSignIn::Account {
        email: Some("zoe@example.com".to_owned()),
        plan: None,
    }
}

fn with_key() -> ProviderSignIn {
    ProviderSignIn::ApiKey { host: None }
}

fn ended() -> ProviderSignIn {
    ProviderSignIn::Ended {
        email: Some("zoe@example.com".to_owned()),
    }
}

fn agy(sign_in: ProviderSignIn, problem: Option<ProviderProblem>) -> ProviderStatus {
    ProviderStatus {
        setup: ProviderSetup::Ready,
        version: Some("1.6.6".to_owned()),
        sign_in,
        problem,
        ..ProviderStatus::unread(AGY)
    }
}

fn suspended() -> ProviderStatus {
    let problem = ProviderProblem::Suspended {
        words: SAID.to_owned(),
        appeal_page: Some("https://example.com/appeal".to_owned()),
        at: at(),
    };
    agy(signed_in(), Some(problem))
}

fn key_refused(words: &str) -> ProviderStatus {
    let problem = ProviderProblem::KeyRefused {
        words: words.to_owned(),
        at: Timestamp::now(),
    };
    agy(with_key(), Some(problem))
}

/// An account whose agents all are signed in, but for how `agy` stands, if it has it.
fn view(agy: Option<ProviderStatus>) -> InstanceView {
    let status = InstanceStatus {
        signed_in_as: Some("someone@example.com".to_owned()),
        providers: agy.into_iter().collect(),
        ..InstanceStatus::stopped(at())
    };
    samples::view("Work", status)
}

struct Kit {
    follower: accounts::Follower,
    watched: Watched,
}

impl Kit {
    fn start(agy: ProviderStatus) -> Self {
        let watched = Watched::new();
        let mut follower = accounts::Follower::new(Arc::clone(&watched.window));
        follower.all(&[view(Some(agy))]);
        Self { follower, watched }
    }

    async fn told(&mut self, agy: impl Into<Option<ProviderStatus>>) -> DeskNotices {
        self.told_status(view(agy.into()).status).await
    }

    async fn told_status(&mut self, status: InstanceStatus) -> DeskNotices {
        let instance = instance();
        let changed = StatusChanged { instance, status };
        self.follower
            .hear(&Event::InstanceStatus(Box::new(changed)));
        self.shown().await
    }

    async fn shown(&self) -> DeskNotices {
        self.watched.after(SIX).await
    }

    fn put_away(&self, id: &str) {
        self.watched.window.dismiss(&[id.to_owned()]);
    }

    /// The turn of a conversation with it failed.
    fn failed(&self, session: &str) {
        let chat: ChatRef = chat(session);
        let source = DeskNoticeSource::default();
        let card = failed(&chat, AGY, Some("403"), &source, at());
        let owner = Owner::ChatEnd(session.to_owned());
        self.watched
            .window
            .set(&owner, vec![card], |_| DeskNoticeEnd::Over);
    }
}

fn card(what: &str) -> String {
    format!("{what}:antigravity:{}", instance())
}

/// All three, and what each says of itself.
#[tokio::test(start_paused = true)]
async fn each_thing_that_waits_for_the_person_is_told_once_and_until_it_is_over() {
    let stopped = |problem| DeskNoticeBody::ProviderStopped {
        provider: AGY,
        problem,
    };
    let sign_in = DeskNoticeBody::SignInNeeded {
        provider: AGY,
        chat: None,
    };
    let all = [
        (
            suspended(),
            "suspended",
            stopped(ProviderTrouble::Suspended),
            "had Antigravity turned off by its provider",
            signed_in(),
        ),
        (
            key_refused(SAID),
            "key_refused",
            stopped(ProviderTrouble::KeyRefused),
            "needs another key for Antigravity",
            with_key(),
        ),
        (
            agy(ended(), None),
            "sign_in",
            sign_in,
            "needs to sign in to Antigravity again",
            signed_in(),
        ),
    ];
    for (status, id, body, what, mended) in all {
        let mut kit = Kit::start(agy(mended.clone(), None));
        assert!(kit.shown().await.notices.is_empty(), "{id}");
        let list = kit.told(status.clone()).await;
        let notice = only(&list).clone();
        assert_eq!(notice.id, card(id));
        assert_eq!(notice.body, body);
        let account = DeskNoticePlace::Account {
            instance: instance(),
            provider: AGY,
        };
        assert_eq!(notice.opens, account);
        assert_eq!(
            (notice.brief.who.as_str(), notice.brief.what.as_str()),
            ("Work", what)
        );
        let said = serde_json::to_string(&notice).unwrap();
        assert!(!said.contains("example.com"), "whose, or its words: {said}");

        assert_eq!(only(&kit.told(status).await), &notice, "it is no newer");
        let list = kit.told(agy(mended, None)).await;
        assert!(list.notices.is_empty(), "{id}");
        assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
    }
}

/// Each refusal has other words and another time.
#[tokio::test(start_paused = true)]
async fn a_key_refused_again_is_no_news_until_another_one_was_taken() {
    let mut kit = Kit::start(agy(with_key(), None));
    let id = card("key_refused");
    assert_eq!(ids(&kit.told(key_refused("API key expired")).await), [&*id]);
    kit.put_away(&id);
    for words in ["invalid api key", "API key expired"] {
        let list = kit.told(key_refused(words)).await;
        assert!(list.notices.is_empty(), "{words}");
    }
    assert!(kit.told(agy(with_key(), None)).await.notices.is_empty());
    let list = kit.told(key_refused("invalid api key")).await;
    assert_eq!(ids(&list), [&*id], "the new one is refused too");
}

#[tokio::test(start_paused = true)]
async fn what_was_put_away_comes_back_only_after_the_account_stood_otherwise() {
    let all = [
        (suspended(), card("suspended")),
        (key_refused(SAID), card("key_refused")),
        (agy(ended(), None), card("sign_in")),
    ];
    for ((status, id), (other, other_s)) in all.iter().zip(all.iter().cycle().skip(1)) {
        let mut kit = Kit::start(status.clone());
        assert_eq!(ids(&kit.shown().await), [&**id]);
        kit.put_away(id);
        for _ in 0..2 {
            let list = kit.told(status.clone()).await;
            assert!(list.notices.is_empty(), "{id}: {:?}", ids(&list));
        }
        assert_eq!(ids(&kit.told(other.clone()).await), [&**other_s]);
        assert_eq!(ids(&kit.told(status.clone()).await), [&**id], "it is news");
    }
}

/// Before the daemon has read how it stands, it says nothing of it.
#[tokio::test(start_paused = true)]
async fn the_next_daemon_brings_back_nothing_that_was_put_away() {
    for (status, id) in [
        (suspended(), card("suspended")),
        (key_refused(SAID), card("key_refused")),
        (agy(ended(), None), card("sign_in")),
    ] {
        let kit = Kit::start(status.clone());
        assert_eq!(ids(&kit.shown().await), [&*id]);
        kit.put_away(&id);
        let kept = kit.watched.window.stack().put_away.take_changed();

        let mut next = Kit::start(ProviderStatus::unread(AGY));
        next.watched
            .window
            .change(|stack, _| stack.put_away.restore(&kept.expect("put away")));
        assert!(next.told(status.clone()).await.notices.is_empty(), "{id}");
        // It was mended, and went wrong again.
        next.told(agy(signed_in(), None)).await;
        assert_eq!(ids(&next.told(status).await), [&*id]);
    }
}

#[tokio::test(start_paused = true)]
async fn one_that_nobody_signed_in_to_asks_for_nothing() {
    let mut kit = Kit::start(ProviderStatus::unread(AGY));
    for sign_in in [
        ProviderSignIn::SignedOut,
        ProviderSignIn::Unknown,
        ProviderSignIn::LeftBehind,
        with_key(),
        signed_in(),
        // They signed out themselves.
        ProviderSignIn::SignedOut,
    ] {
        let list = kit.told(agy(sign_in.clone(), None)).await;
        assert!(list.notices.is_empty(), "{sign_in:?}");
    }
    assert_eq!(kit.told(suspended()).await.notices.len(), 1);
    let list = kit.told(agy(ProviderSignIn::SignedOut, None)).await;
    assert!(list.notices.is_empty(), "they gave it up");
}

#[tokio::test(start_paused = true)]
async fn what_is_not_said_leaves_the_card_as_it_is() {
    let mut kit = Kit::start(suspended());
    kit.shown().await;
    let unknown = agy(signed_in(), Some(ProviderProblem::Unknown));
    for unsaid in [ProviderStatus::unread(AGY), unknown, suspended()] {
        let list = kit.told(unsaid.clone()).await;
        assert_eq!(ids(&list), [card("suspended")], "{unsaid:?}");
    }
}

/// Somebody who is switched off need not sign in as well.
#[tokio::test(start_paused = true)]
async fn an_account_says_one_thing_of_it_at_a_time() {
    let mut kit = Kit::start(agy(ended(), None));
    assert_eq!(ids(&kit.shown().await), [card("sign_in")]);
    let off = ProviderStatus {
        sign_in: ended(),
        ..suspended()
    };
    assert_eq!(ids(&kit.told(off).await), [card("suspended")]);
    assert_eq!(ids(&kit.told(key_refused("")).await), [card("key_refused")]);
}

#[tokio::test(start_paused = true)]
async fn the_cards_of_the_three_providers_stand_apart() {
    let mut kit = Kit::start(suspended());
    let codex = |sign_in| CodexStatus {
        setup: CodexSetup::Ready,
        version: None,
        sign_in,
        signing_in: None,
    };
    let with = |claude_ended, codex_in, agy| InstanceStatus {
        sign_in_ended: claude_ended,
        codex: Some(codex(codex_in)),
        ..view(Some(agy)).status
    };
    let gone = || CodexSignIn::Ended { email: None };
    let back = || CodexSignIn::SignedIn {
        email: None,
        plan: None,
        is_key: false,
        is_own_service: false,
    };
    let claude_s = format!("sign_in:{}", instance());
    let codex_s = format!("sign_in:codex:{}", instance());
    let mut all = [claude_s.clone(), codex_s.clone(), card("suspended")];
    all.sort();
    let sorted = |list: &DeskNotices| {
        let mut ids: Vec<_> = ids(list).into_iter().map(str::to_owned).collect();
        ids.sort();
        ids
    };
    let list = kit.told_status(with(true, gone(), suspended())).await;
    assert_eq!(sorted(&list), all);
    let mended = agy(signed_in(), None);
    let list = kit.told_status(with(true, gone(), mended)).await;
    let mut others = [claude_s, codex_s];
    others.sort();
    assert_eq!(sorted(&list), others, "Antigravity is back");
    let list = kit.told_status(with(true, gone(), suspended())).await;
    assert_eq!(sorted(&list), all);
    let list = kit.told_status(with(false, back(), suspended())).await;
    assert_eq!(sorted(&list), [card("suspended")], "the other two are back");
}

/// Whichever comes first, within the time a failure waits before it shows.
#[tokio::test(start_paused = true)]
async fn what_its_conversations_and_members_ran_into_is_told_by_the_account_alone() {
    let member = TeamMemberRef::Antigravity(instance());
    let down = || trouble(&member, "Work", CrewProblem::CannotStart, None, at());
    for (status, id) in [
        (suspended(), "suspended"),
        (key_refused(SAID), "key_refused"),
        (agy(ended(), None), "sign_in"),
    ] {
        for is_account_first in [true, false] {
            let mut kit = Kit::start(agy(signed_in(), None));
            let fail = |kit: &Kit| {
                kit.failed("one");
                kit.failed("two");
                let owner = Owner::Worker(member.key());
                let window = &kit.watched.window;
                window.set(&owner, vec![down()], |_| DeskNoticeEnd::Over);
            };
            if !is_account_first {
                fail(&kit);
                kit.watched.after(Duration::from_secs(1)).await;
            }
            let list = kit.told(status.clone()).await;
            assert_eq!(ids(&list), [card(id)]);
            if is_account_first {
                fail(&kit);
                assert_eq!(ids(&kit.shown().await), [card(id)]);
            }
            // Mended, there is nothing left to tell of them.
            let list = kit.told(agy(signed_in(), None)).await;
            assert!(list.notices.is_empty(), "{id}: {:?}", ids(&list));
            kit.failed("three");
            assert_eq!(kit.shown().await.notices.len(), 1, "one of its own");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_failure_told_before_stays_beside_what_the_account_says_later() {
    let mut kit = Kit::start(agy(signed_in(), None));
    kit.failed("one");
    assert_eq!(kit.shown().await.notices.len(), 1);
    assert_eq!(kit.told(suspended()).await.notices.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn an_account_without_it_has_no_card_of_it() {
    let mut kit = Kit::start(suspended());
    assert_eq!(kit.shown().await.notices.len(), 1);
    assert!(kit.told(None).await.notices.is_empty());
    let list = kit.told(suspended()).await;
    assert_eq!(ids(&list), [card("suspended")], "it was added again");
    kit.follower
        .hear(&Event::InstanceRemoved(Removed { id: instance() }));
    assert!(kit.shown().await.notices.is_empty(), "the account is gone");
}

/// The crew says of a refused key that nobody is signed in.
#[tokio::test(start_paused = true)]
async fn a_member_s_refused_key_has_the_account_s_card_alone() {
    let member = TeamMemberRef::Antigravity(instance());
    for is_account_first in [true, false] {
        let mut kit = Kit::start(agy(with_key(), None));
        let down = |kit: &Kit| {
            let card = trouble(&member, "Work", CrewProblem::SignedOut, None, at());
            let owner = Owner::Worker(member.key());
            let window = &kit.watched.window;
            window.set(&owner, vec![card], |_| DeskNoticeEnd::Over);
        };
        if !is_account_first {
            down(&kit);
        }
        let list = kit.told(key_refused(SAID)).await;
        assert_eq!(ids(&list), [card("key_refused")], "{is_account_first}");
        if is_account_first {
            down(&kit);
            assert_eq!(ids(&kit.shown().await), [card("key_refused")]);
        }
    }
}

/// Where the account says nothing of its own, the member's still shows.
#[tokio::test(start_paused = true)]
async fn a_member_that_nobody_is_signed_in_for_says_so() {
    let member = TeamMemberRef::Antigravity(instance());
    let kit = Kit::start(agy(ProviderSignIn::SignedOut, None));
    let card_of = trouble(&member, "Work", CrewProblem::SignedOut, None, at());
    let owner = Owner::Worker(member.key());
    kit.watched
        .window
        .set(&owner, vec![card_of], |_| DeskNoticeEnd::Over);
    assert_eq!(ids(&kit.shown().await), [card("sign_in")]);
}

/// Its status comes again with every change of anything about it. That it works ends what was
/// said of it before, and nothing that was said since.
#[tokio::test(start_paused = true)]
async fn an_account_that_works_on_ends_nothing_that_a_member_said_since() {
    let member = TeamMemberRef::Antigravity(instance());
    let works = || agy(signed_in(), None);
    let mut kit = Kit::start(works());
    let down = |kit: &Kit| {
        let card = trouble(&member, "Work", CrewProblem::SignedOut, None, at());
        let owner = Owner::Worker(member.key());
        let window = &kit.watched.window;
        window.set(&owner, vec![card], |_| DeskNoticeEnd::Over);
    };
    let id = card("sign_in");
    down(&kit);
    assert_eq!(ids(&kit.shown().await), [&*id]);
    assert_eq!(ids(&kit.told(works()).await), [&*id], "it still stands");
    kit.put_away(&id);
    assert!(kit.told(works()).await.notices.is_empty());
    down(&kit);
    let list = kit.shown().await;
    assert!(list.notices.is_empty(), "put away: {:?}", ids(&list));

    // Signed in again meanwhile, it is over, and news when a member says it after that.
    kit.told(agy(ended(), None)).await;
    assert!(kit.told(works()).await.notices.is_empty());
    down(&kit);
    assert_eq!(ids(&kit.shown().await), [&*id]);
}
