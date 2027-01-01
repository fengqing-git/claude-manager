//! A conversation put under another one by the account's links, or that goes on under another id:
//! what waits between it and the others goes along, and nothing goes in twice.

use std::path::PathBuf;

use cm_model::Provider::Antigravity;
use cm_model::{Environment, HardwareProfile, InstanceName, Locale, Resources, Timezone};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::*;
use crate::chat::service::Found;
use crate::chat::sub_sessions::pairs::{Pair, Pairs};
use crate::conversations::Whose;

/// Another of the person's conversations.
pub(super) const OTHER: &str = "3f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// The agents that name a conversation only once it runs.
pub(super) const NAMED_LATE: [Provider; 2] = [Codex, Antigravity];

pub(super) fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    let made = store.create_instance(NewInstanceRecord {
        id,
        name: InstanceName::parse(name).expect("a name"),
        color: None,
        proxy_id: None,
        environment: Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse("en_US.UTF-8").expect("a locale"),
        },
        resources: Resources::DEFAULT,
        hardware: HardwareProfile::default(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        disk_location: None,
        has_claude: true,
        has_codex: true,
        has_antigravity: false,
        created_at: Timestamp::UNIX_EPOCH,
    });
    made.expect("an account");
    id
}

impl World {
    /// Where the account keeps who is whose sub-session.
    pub(super) fn with_links(agents: &[Provider]) -> Self {
        let mut store = Store::open_in_memory().expect("a store");
        let account = account(&mut store, "Work");
        let dir = tempfile::tempdir().expect("a folder");
        Self::linked(dir, account, agents, Some(StoreHandle::new(store)))
    }

    pub(super) fn links(&self) -> StoreHandle {
        let links = self.service.surroundings.archive.links();
        links.expect("a store")
    }

    /// `session` is put under `parent`, or taken out from under any.
    pub(super) async fn link(&self, session: &str, parent: Option<&str>) {
        self.link_in(self.account, session, parent).await;
    }

    /// The same as `account` is told of it.
    pub(super) async fn link_in(&self, account: InstanceId, session: &str, parent: Option<&str>) {
        let session = session.to_owned();
        let parent = parent.map(str::to_owned);
        let links = self.links();
        let linked = links.call(move |store| {
            let now = Timestamp::now();
            match parent {
                Some(parent) => store.link_conversation(account, &session, &parent, None, now),
                None => store.unlink_conversation(account, &session, now),
            }
        });
        assert!(linked.await.expect("it is kept"));
    }

    /// `former` goes on as `session`, whoever gave it that id.
    async fn goes_on_as(&self, former: &'static str, session: &'static str) {
        let (account, links) = (self.account, self.links());
        let handed = links.call(move |store| {
            store.hand_over_conversation_links(account, former, session, Timestamp::now())
        });
        assert!(handed.await.expect("it is kept"));
    }

    pub(super) fn whose(&self, session: &str) -> Whose {
        self.links().links().whose(self.account, session)
    }

    pub(super) async fn is_under(&self, session: &str, parent: &str) {
        let is_so = || (self.whose(session) == Whose::Of(parent.to_owned())).then_some(());
        until("its place", is_so).await;
    }

    /// Where what waits for each conversation is kept, and beside it how it stands with others.
    pub(super) fn kept(&self) -> (PathBuf, PathBuf) {
        let folder = self.dir.path().join("data/sub_sessions");
        let pairs = folder.join(exchanges::KEPT_FOLDER);
        (folder, pairs)
    }

    /// The person clears the conversation of `side`, which goes on in `next`: the one it was in is
    /// found as one that ended. Its monitor sees to the links by the time it is told of that end.
    pub(super) async fn clears(&self, side: &Side, next: &str) {
        let former = side.live.chat();
        side.script.status_first();
        side.script.lines([
            event(json!({"kind": "command_output", "name": "clear", "args": "", "text": ""})),
            event(json!({"kind": "turn_start", "turn": "n1", "session": next})),
        ]);
        tokio::time::sleep(Duration::from_millis(50)).await;
        side.script.lines([]);
        let is_over = || {
            let found = self.service.find(&former);
            matches!(found, Found::Ended { .. }).then_some(())
        };
        until("the end of the one before", is_over).await;
    }

    pub(super) async fn is_waiting(&self, side: &Side, parcels: &[Parcel]) {
        let is_so = || (self.waiting(side) == parcels).then_some(());
        until("what waits", is_so).await;
    }
}

impl Side {
    /// It works, so what is said to it waits.
    pub(super) async fn is_busy(&self) {
        self.starts_a_turn();
        let works = || {
            let status = self.live.runner.status().borrow().clone();
            (status.agent_state() == cm_chat_proto::ConversationState::Replying).then_some(())
        };
        until("a turn", works).await;
    }
}

pub(super) fn message(text: &str) -> Parcel {
    Parcel::Message {
        text: text.to_owned(),
    }
}

pub(super) fn report(id: &str, reply: &str) -> Parcel {
    Parcel::Report {
        report: Report {
            id: id.to_owned(),
            title: "Login".to_owned(),
            outcome: TurnOutcome::Answer,
            reply: reply.to_owned(),
            switch: None,
            agent: None,
            at: None,
        },
    }
}

/// They had gone back and forth ten times, and the person was asked whether they go on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_two_held_goes_along_and_nobody_is_asked_about_them_any_more() {
    for agent in NAMED_LATE {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(Claude, PARENT, None).await;
        let other = world.open(Claude, OTHER, None).await;
        let child = world.open(agent, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;
        world.after_ten(&parent, &child).await;
        assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
        world.reports(&child, "the last answer");
        let card = world.card_in(&parent).await;
        assert!(world.waiting(&parent).is_empty() && world.waiting(&child).is_empty());

        world.link(CHILD, Some(OTHER)).await;
        let told = other.takes("the last answer").await;
        assert!(
            told.contains(&format!("(id {CHILD}), with {},", agent.name())),
            "{told}"
        );
        world.is_waiting(&child, &[message("the eleventh")]).await;
        let is_withdrawn = async {
            while state_of(&parent.own_cards().await[0]) != &CardState::Cancelled {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let withdrawn = tokio::time::timeout(PATIENCE, is_withdrawn).await;
        withdrawn.expect("its card asks no more");
        assert_eq!(parent.own_cards().await[0].id, card.id);
        assert!(
            world.waiting(&parent).is_empty(),
            "it is that one's no more"
        );
        // With the other one it begins anew.
        assert_eq!(world.goes(&other, &child, "question 1"), Fate::Sent);
    }
}

/// What it said until then is still heard where it was; nobody hears the rest, and it takes no
/// more from there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_taken_out_from_under_another_answers_nobody_from_then_on() {
    for agent in Provider::ALL {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(Claude, PARENT, None).await;
        let child = world.open(agent, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;
        parent.is_busy().await;
        world.reports(&child, "The first answer.");
        child.starts_a_turn();

        world.link(CHILD, None).await;
        let is_nobodys = || family::children(&world.service, &parent.live).is_empty();
        until("nobody's", || is_nobodys().then_some(())).await;
        world.says_last(&child, "The last answer.").await;
        let sent = world.sends(&parent, "c-1", CHILD, "Go on").await;
        assert_eq!(sent.decision, Decision::Deny, "{sent:?}");
        parent.ends_its_turn("Done here.");
        let told = parent.takes("The first answer.").await;
        assert!(!told.contains("The last answer."), "{told}");
        parent.ends_its_turn("I see.");
        tokio::time::sleep(A_WHILE).await;
        assert_eq!(parent.script.sent("fill_prompt").len(), 1, "{agent:?}");
        assert_eq!(world.whose(CHILD), Whose::Nobodys);
    }
}

/// What it says of itself is said as it is with the one it is under now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_that_waited_names_its_agent_to_one_with_another_alone() {
    for (own, another) in [
        (Claude, Codex),
        (Codex, Claude),
        (Claude, Antigravity),
        (Antigravity, Claude),
    ] {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(own, PARENT, None).await;
        let other = world.open(another, OTHER, None).await;
        let child = world.open(Claude, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;
        parent.is_busy().await;
        world.reports(&child, "All green.");
        assert_eq!(world.waiting(&parent).len(), 1);

        world.link(CHILD, Some(OTHER)).await;
        let told = other.takes("All green.").await;
        let is_named = told.contains(&format!("(id {CHILD}), with Claude,"));
        assert_eq!(is_named, another != Claude, "{told}");
        assert!(world.waiting(&parent).is_empty());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_id_its_agent_gives_a_conversation_keeps_its_place_and_its_sub_sessions() {
    for agent in NAMED_LATE {
        let world = World::with_links(&Provider::ALL);
        let _above = world.open(Claude, OTHER, None).await;
        let live = world.runs(agent, started(OTHER_CHILD), Some(OTHER)).await;
        let stand_in = live.chat().session;
        let child = world.open(Claude, CHILD, Some(&stand_in)).await;
        world.is_under(CHILD, &stand_in).await;
        let children = || {
            let found = family::children(&world.service, &live);
            let ids = found.into_iter().map(|(live, _)| live.chat().session);
            ids.collect::<Vec<_>>()
        };
        assert_eq!(children(), [CHILD]);
        assert_eq!(world.whose(&stand_in), Whose::Unheard, "no id of its own");

        let parent = world.up(Arc::clone(&live), PARENT);
        assert_eq!(parent.live.chat().session, PARENT);
        assert_eq!(children(), [CHILD], "also before the links hear of it");
        world.is_under(PARENT, OTHER).await;
        world.is_under(CHILD, PARENT).await;
        assert_eq!(children(), [CHILD]);
        world.reports(&child, "All green.");
        parent.takes("All green.").await;
    }
}

/// A copy takes the place of one that is closed: what waits for it, and how it stood with those
/// it started and with the one it is under.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_kept_of_a_closed_one_goes_along_to_its_new_id_once() {
    let world = World::with_links(&[Claude, Codex]);
    let (folder, kept) = world.kept();
    let pair = |count| Pair {
        count,
        ..Pair::default()
    };
    outbox::save(
        &folder,
        PARENT,
        &[report(CHILD, "Older."), message("Go on")],
    );
    outbox::save(&folder, OTHER, &[report(CHILD, "Newer.")]);
    let of = |id: &str, count| Pairs::from([(id.to_owned(), pair(count))]);
    pairs::save(&kept, PARENT, &of(CHILD, 3));
    pairs::save(&kept, OTHER_CHILD, &of(PARENT, 4));
    world.link(CHILD, Some(PARENT)).await;
    world.link(PARENT, Some(OTHER_CHILD)).await;

    world.goes_on_as(PARENT, OTHER).await;
    for _ in 0..2 {
        handed_over(&world.service, world.account, PARENT, OTHER).await;
        assert!(outbox::load(&folder, PARENT).is_empty());
        assert_eq!(
            outbox::load(&folder, OTHER),
            [message("Go on"), report(CHILD, "Newer.")]
        );
        assert!(pairs::load(&kept, PARENT).is_empty());
        assert_eq!(pairs::load(&kept, OTHER), of(CHILD, 3));
        assert_eq!(pairs::load(&kept, OTHER_CHILD), of(OTHER, 4));
    }
    assert_eq!(world.whose(CHILD), Whose::Of(OTHER.to_owned()));
}

/// The copy may run by the time it is told of, and so may the one it came from.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_goes_into_the_copy_that_runs_but_not_away_from_one_that_does() {
    let world = World::with_links(&[Claude]);
    let (folder, _) = world.kept();
    let former = world.open(Claude, PARENT, None).await;
    let copy = world.open(Claude, OTHER, None).await;
    former.is_busy().await;
    copy.is_busy().await;
    assert!(delivery::post(
        world.rules(),
        &former.live,
        message("Go on")
    ));
    handed_over(&world.service, world.account, PARENT, OTHER).await;
    assert_eq!(world.waiting(&former), [message("Go on")]);
    assert!(world.waiting(&copy).is_empty());

    world.puts_away(&former).await;
    handed_over(&world.service, world.account, PARENT, OTHER).await;
    assert_eq!(world.waiting(&copy), [message("Go on")]);
    assert!(outbox::load(&folder, PARENT).is_empty());
    assert_eq!(outbox::load(&folder, OTHER), [message("Go on")]);
}

/// The one a start names is the one it was under when that start was made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_opened_again_is_whose_the_links_say() {
    let world = World::with_links(&[Claude]);
    let placed = |start: LaunchStart, said: Option<&str>| {
        let mut config = RunnerConfig::new(start, LaunchChoice::default());
        config.parent = said.map(str::to_owned);
        config.is_sub_session = said.is_some();
        place_start(&world.service, world.account, &mut config);
        assert_eq!(config.is_sub_session, config.parent.is_some());
        config.parent
    };
    assert_eq!(placed(resumed(CHILD), None), None);
    let said = placed(resumed(CHILD), Some(PARENT));
    assert_eq!(said.as_deref(), Some(PARENT), "nobody ever said");

    world.link(CHILD, Some(OTHER)).await;
    for said in [None, Some(PARENT)] {
        assert_eq!(placed(resumed(CHILD), said).as_deref(), Some(OTHER));
    }
    // A new one is started from where its start says.
    let new = placed(started(CHILD), Some(PARENT));
    assert_eq!(new.as_deref(), Some(PARENT));

    world.link(CHILD, None).await;
    assert_eq!(placed(resumed(CHILD), Some(PARENT)), None);
}

/// What is said to the one before is not said to the one that runs, however busy the store is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_clear_ended_is_found_as_that_before_the_links_hear_of_it() {
    for agent in Provider::ALL {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(Claude, PARENT, None).await;
        let child = world.open(agent, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;

        let (links, (begins, begun)) = (world.links(), tokio::sync::oneshot::channel());
        let (ends, ended) = std::sync::mpsc::channel::<()>();
        let work = tokio::spawn(async move {
            let work = links.call(move |_| {
                let _ = begins.send(());
                let _ = ended.recv();
                Ok(())
            });
            work.await
        });
        begun.await.expect("the store at work");
        world.clears(&parent, OTHER).await;
        assert_eq!(world.whose(CHILD), Whose::Of(PARENT.to_owned()));
        drop(ends);
        work.await.expect("no panic").expect("its end");
        world.is_under(CHILD, OTHER).await;
        world.reports(&child, "All green.");
        // It is still at what the person wrote after `/clear`.
        parent.script.line(event(json!({
            "kind": "turn_end", "turn": "n1", "reason": "end_turn", "detail": "",
        })));
        parent.takes("All green.").await;
    }
}

/// `/branch` goes on in another session. The one it left is a conversation of its own, once that
/// is opened again beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_opened_again_beside_what_went_on_from_it_has_its_own() {
    // Which of the two is looked at first is chance.
    for _ in 0..8 {
        let world = World::with_links(&[Claude]);
        let branch = world.open(Claude, PARENT, None).await;
        let goes_on = json!({"kind": "turn_start", "turn": "n1", "session": OTHER});
        branch.script.line(event(goes_on));
        let is_on = || (branch.live.chat().session == OTHER).then_some(());
        until("its new session", is_on).await;
        let original = world.runs(Claude, resumed(PARENT), None).await;
        let original = world.up(original, PARENT);

        let child = world.open(Claude, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;
        world.reports(&child, "All green.");
        world
            .is_waiting(&original, &[report(CHILD, "All green.")])
            .await;
        assert!(world.waiting(&branch).is_empty());
    }
}

/// The two went back and forth ten times, and [`CHILD`], with `agent`, was closed: the card that
/// asks about the message held for it.
pub(super) async fn closed(world: &World, parent: &Side, agent: Provider) -> ChatItem {
    let child = world.open(agent, CHILD, Some(PARENT)).await;
    world.is_under(CHILD, PARENT).await;
    world.after_ten(parent, &child).await;
    let sent = world.sends(parent, "c-1", CHILD, "the eleventh").await;
    assert_eq!(sent.answers["outcome"], "held", "{sent:?}");
    let card = world.card_in(parent).await;
    child.script.account_stopping();
    world.puts_away(&child).await;
    card
}

pub(super) async fn lets_go(world: &World, side: &Side, card: &ChatItem) {
    let done = world.presses(side, &card.id, Some("继续"), None).await;
    assert_eq!(done, Ok(ChatCommandResult::Done));
}

impl World {
    /// How many messages the conversation `session` holds for [`CHILD`].
    pub(super) fn holds(&self, session: &str) -> usize {
        let mut pairs = pairs::load(&self.kept().1, session);
        pairs.remove(CHILD).map_or(0, |pair| pair.held.len())
    }
}

/// Once the two may go on, what was held goes in as it is opened again, whoever it is under.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_held_for_a_closed_one_reaches_it_under_another_too() {
    for agent in NAMED_LATE {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(Claude, PARENT, None).await;
        let _other = world.open(Claude, OTHER, None).await;
        let card = closed(&world, &parent, agent).await;
        world.link(CHILD, Some(OTHER)).await;

        lets_go(&world, &parent, &card).await;
        let child = world.opens_again(agent, CHILD).await;
        child.takes("the eleventh").await;
        assert_eq!(world.holds(PARENT), 0);
    }
}

/// It is open under the other one by then: nobody is told that it is closed. Until the person says
/// that the two go on, it takes nothing along.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_held_for_one_that_is_open_elsewhere_by_then_goes_in() {
    let world = World::with_links(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let _other = world.open(Claude, OTHER, None).await;
    let card = closed(&world, &parent, Codex).await;
    world.link(CHILD, Some(OTHER)).await;

    let child = world.opens_again(Codex, CHILD).await;
    tokio::time::sleep(A_WHILE).await;
    assert!(child.script.sent("fill_prompt").is_empty(), "not yet");
    assert_eq!(world.holds(PARENT), 1);
    lets_go(&world, &parent, &card).await;
    child.takes("the eleventh").await;
    assert!(world.waiting(&parent).is_empty(), "it is not closed");
}

/// The person let it go first, and put the closed one elsewhere then. The one that holds it may be
/// closed too as it is opened again: once both are open, it goes in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_let_go_already_finds_it_where_it_is_put_then() {
    for is_open in [true, false] {
        let world = World::with_links(&[Claude, Codex]);
        let parent = world.open(Claude, PARENT, None).await;
        let card = closed(&world, &parent, Codex).await;
        lets_go(&world, &parent, &card).await;
        world.link(CHILD, Some(OTHER)).await;
        if !is_open {
            parent.script.account_stopping();
            world.puts_away(&parent).await;
        }

        let child = world.opens_again(Codex, CHILD).await;
        if !is_open {
            tokio::time::sleep(A_WHILE).await;
            assert!(child.script.sent("fill_prompt").is_empty());
            world.open(Claude, PARENT, None).await;
        }
        child.takes("the eleventh").await;
        assert_eq!(world.holds(PARENT), 0);
    }
}

/// Both conversations it was under hold something for it: it hears each once, and whose it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_one_hears_what_each_of_two_held_for_it_once() {
    let world = World::with_links(&[Claude, Codex]);
    let parent = world.open(Claude, PARENT, None).await;
    let other = world.open(Claude, OTHER, None).await;
    let first = closed(&world, &parent, Codex).await;
    world.link(CHILD, Some(OTHER)).await;
    let child = world.opens_again(Codex, CHILD).await;
    world.after_ten(&other, &child).await;
    let sent = world.sends(&other, "c-1", CHILD, "the twelfth").await;
    assert_eq!(sent.answers["outcome"], "held", "{sent:?}");
    let second = world.card_in(&other).await;
    child.script.account_stopping();
    world.puts_away(&child).await;

    lets_go(&world, &parent, &first).await;
    lets_go(&world, &other, &second).await;
    let child = world.opens_again(Codex, CHILD).await;
    let texts = || {
        let fills = child.script.sent("fill_prompt").into_iter();
        let texts = fills.filter_map(|fill| fill["text"].as_str().map(str::to_owned));
        texts
            .filter(|text| text.contains("the "))
            .collect::<Vec<_>>()
    };
    let mut left = vec!["the eleventh", "the twelfth"];
    while !left.is_empty() {
        let next = || {
            let texts = texts();
            left.iter()
                .position(|words| texts.iter().any(|text| text.contains(words)))
        };
        let words = left.remove(until("the next message", next).await);
        let text = child.takes(words).await;
        let whose = "[Message from the Claude conversation that started this one, ";
        assert!(text.starts_with(whose), "{text}");
        child.ends_its_turn("Done.");
    }
    tokio::time::sleep(A_WHILE).await;
    for words in ["the eleventh", "the twelfth"] {
        let texts = texts();
        let told = texts.iter().filter(|text| text.contains(words));
        assert_eq!(told.count(), 1, "{texts:?}");
    }
    assert_eq!((world.holds(PARENT), world.holds(OTHER)), (0, 0));
}

/// `/clear` left the session the other knows it by, and it was closed then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_held_for_one_that_was_cleared_reaches_it_as_it_is_opened_again() {
    for agent in NAMED_LATE {
        let world = World::with_links(&Provider::ALL);
        let parent = world.open(agent, PARENT, None).await;
        let child = world.open(Claude, CHILD, Some(PARENT)).await;
        world.is_under(CHILD, PARENT).await;
        world.after_ten(&parent, &child).await;
        assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
        let card = world.card_in(&parent).await;
        world.clears(&child, OTHER_CHILD).await;
        world.is_under(OTHER_CHILD, PARENT).await;
        child.script.account_stopping();
        world.puts_away(&child).await;
        lets_go(&world, &parent, &card).await;

        let choice = LaunchChoice::default();
        let mut config = RunnerConfig::new(resumed(OTHER_CHILD), choice);
        config.chain = vec![CHILD.to_owned()];
        let live = world.runs_with(world.account, config).await;
        let child = world.up(live, OTHER_CHILD);
        child.takes("the eleventh").await;
        assert_eq!(world.holds(PARENT), 0);
    }
}
