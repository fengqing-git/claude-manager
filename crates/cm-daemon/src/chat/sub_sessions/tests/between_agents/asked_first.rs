//! Whether the person is asked before a sub-session opens, which uses up what they pay for: alike
//! for the two agents whose tools for it are the daemon's own.

use cm_chat_proto::PermissionModeId;
use cm_model::Provider::Antigravity;
use pretty_assertions::assert_eq;

use super::*;

/// Long enough for one that asks nobody to open.
const IN_NO_TIME: Duration = Duration::from_millis(500);

/// `parent` calls for one. `is_said`: the model says that the person asked for it.
async fn calls(world: &World, parent: &Side, call: &str, is_said: bool) -> Option<Answered> {
    let mut input = asks_for_one(Some(Claude));
    input["isAsked"] = json!(is_said);
    let kind = AppRequestKind::StartSession;
    let asked = world.rules().call(&parent.live, call, kind, Some(input));
    tokio::time::timeout(PATIENCE, asked).await.ok().flatten()
}

/// It waits until the person chooses, here not to have it.
async fn asks_first(world: &World, parent: &Side, call: &str, is_said: bool) {
    let viewer = Viewer::window("main", ViewerPlace::Tab, 1, Vec::new());
    let skip = ChatCommand {
        chat: parent.live.chat(),
        key: call.to_owned(),
        action: ChatAction::Answer {
            card: call.to_owned(),
            answer: CardAnswer::SubSession { is_started: false },
        },
        viewer: None,
    };
    let open = world.service.lives().len();
    let (told, ()) = tokio::join!(calls(world, parent, call, is_said), async {
        tokio::time::sleep(IN_NO_TIME).await;
        assert_eq!(world.service.lives().len(), open, "{call}: nothing opened");
        let answered = world.rules().answer(&parent.live, &viewer, &skip).await;
        assert!(answered.is_some_and(|answered| answered.is_ok()), "{call}");
    });
    let told = told.expect("an answer in time");
    assert_eq!(told.answers["outcome"], "skipped", "{call}: {told:?}");
}

/// It opens and nobody was asked.
async fn opens_at_once(world: &World, parent: &Side, call: &str) -> Side {
    let known = hosts(world);
    let (told, child) = tokio::join!(calls(world, parent, call, true), async {
        let is_new = |live: &Arc<Live>| !known.contains(&live.host.id);
        let found = || world.service.lives().into_iter().find(is_new);
        world.up(until("a sub-session", found).await, CHILD)
    });
    let told = told.expect("an answer in time");
    assert_eq!(told.answers["outcome"], "started", "{call}: {told:?}");
    child
}

fn hosts(world: &World) -> Vec<String> {
    let lives = world.service.lives().into_iter();
    lives.map(|live| live.host.id.clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_person_is_asked_before_one_opens_alike_by_both() {
    let each = [Codex, Antigravity].map(|own| async move {
        let world = World::with(&[own, Claude]);
        let parent = world.open(own, PARENT, None).await;
        parent.starts_a_turn();
        asks_first(&world, &parent, "nobody wrote anything", true).await;
        parent.ends_its_turn("Never mind.");

        let ask = "Hand the login page to another one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        asks_first(&world, &parent, "the model's own idea", false).await;
        let child = opens_at_once(&world, &parent, "the person's wish").await;
        asks_first(&world, &parent, "a second for the same words", true).await;
        parent.ends_its_turn("It is on its way.");

        child.takes("Fix the login page").await;
        child.ends_its_turn("The person asked for another one.");
        parent.takes("[Sub-session update]").await;
        asks_first(&world, &parent, "after a report", true).await;
        parent.ends_its_turn("I shall not.");

        // Where the agent asks for nothing else either.
        let mode = PermissionModeId::Bypass;
        parent.script.runs_with(mode, "a-model-of-its-own", "high");
        parent.starts_a_turn();
        asks_first(&world, &parent, "in the mode that asks nobody", true).await;
    });
    let [codex, antigravity] = each;
    tokio::join!(codex, antigravity);
}
