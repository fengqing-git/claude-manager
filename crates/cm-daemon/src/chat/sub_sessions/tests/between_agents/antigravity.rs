//! One with Antigravity, on either side: what the two are told of each other is what any two with
//! different agents are, and one that does not begin says why in words of its own.

use cm_chat::conversation::OwnCard;
use cm_chat::translate::sub_session_ask_of;
use cm_chat_proto::Card;
use cm_model::Provider::Antigravity;
use cm_proto::ErrorCode;
use pretty_assertions::assert_eq;

use super::opening::{answers_of_its_folder, asks_for_one_in_a_worktree};
use super::*;

const ALL: [Provider; 3] = [Claude, Codex, Antigravity];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_hands_on_a_task_and_takes_one_as_the_others_do() {
    for (own, other) in [
        (Antigravity, Claude),
        (Antigravity, Codex),
        (Claude, Antigravity),
        (Codex, Antigravity),
    ] {
        let world = World::with(&ALL);
        let parent = world.open(own, PARENT, None).await;
        let ask = "Hand the login page to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;

        let (told, child) = world.starts(&parent, Some(other)).await;
        assert_eq!(told.decision, Decision::Allow, "{told:?}");
        assert_eq!(told.answers["agent"], other.name());
        assert_eq!(child.live.host.provider, other);
        let id = told.answers["id"].as_str().expect("an id").to_owned();
        assert_eq!(id, child.live.chat().session);
        // Claude goes by the one it was started under, and any other names itself.
        assert_eq!(id == CHILD, other != Claude, "{id}");
        let brief = child.takes("Fix the login page").await;
        let from = format!("which is with {}.", own.name());
        assert!(brief.contains(&from), "{brief}");
        parent.ends_its_turn("It is on its way.");

        child.ends_its_turn("The login page works again.");
        let report = parent.takes("[Sub-session update]").await;
        let said = format!(
            "\"Login\" (id {id}), with {}, finished a turn. Its last reply:\n> The login page \
             works again.",
            other.name()
        );
        assert!(report.contains(&said), "{report}");

        let sent = world.sends(&parent, "c-2", &id, "And the logout?").await;
        assert_eq!(sent.decision, Decision::Allow, "{sent:?}");
        parent.ends_its_turn("I asked again.");
        let asked = child.takes("And the logout?").await;
        let head = format!(
            "[Message from the {} conversation that started this one, ",
            own.name()
        );
        assert!(asked.starts_with(&head), "{asked}");
    }
}

/// Nobody but the person lets one start: not the model's word that they asked for it, once the
/// turn is not theirs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_opens_before_the_person_said_yes() {
    let world = World::with(&ALL);
    let parent = world.open(Antigravity, PARENT, None).await;
    parent.starts_a_turn();
    let input = Some(asks_for_one(Some(Claude)));
    let request = ChatAppRequest {
        id: "7".to_owned(),
        kind: AppRequestKind::StartSession,
        input,
        is_withdrawn: false,
    };
    assert!(world.rules().request(&parent.live, request));
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(world.service.lives().len(), 1, "nothing opened");
}

/// The folder is looked at by the one that asks, and the other begins in the worktree.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_works_in_a_new_worktree_as_the_others_do() {
    for (own, other) in [
        (Antigravity, Claude),
        (Claude, Antigravity),
        (Antigravity, Antigravity),
    ] {
        let world = World::with(&ALL);
        let parent = world.open(own, PARENT, None).await;
        answers_of_its_folder(&parent.script, "ready");
        let ask = "Hand the login page to the other one";
        parent.is_told_by_the_person(world.rules(), ask).await;
        let input = asks_for_one_in_a_worktree(other);
        let gets_going = |live| world.up(live, CHILD);
        let (told, child) = world.starts_from(&parent, input, gets_going).await;
        assert_eq!(told.decision, Decision::Allow, "{told:?}");
        assert_eq!(told.answers["worktree"], true);
        assert_eq!(child.script.started_with()["isInNewWorktree"], true);
        child.takes("Fix the login page").await;
    }
}

/// The start card of `input`, as the conversation draws it from its call.
async fn draws(side: &Side, item: &str, input: &Value) {
    let card = OwnCard {
        id: item.to_owned(),
        card: Card {
            ask: sub_session_ask_of(cm_chat_proto::Provider::Antigravity, Some(input)),
            state: CardState::Pending,
            words: Vec::new(),
        },
    };
    side.live.runner.own_card(card).await.expect("it runs");
}

/// The person presses Start or Skip on the card `item`, once it waits.
async fn chooses(world: &World, side: &Side, item: &str, is_started: bool) {
    let viewer = Viewer::window("main", ViewerPlace::Tab, 1, Vec::new());
    let command = ChatCommand {
        chat: side.live.chat(),
        key: "k1".to_owned(),
        action: ChatAction::Answer {
            card: item.to_owned(),
            answer: CardAnswer::SubSession { is_started },
        },
        viewer: None,
    };
    let deadline = Instant::now() + PATIENCE;
    while !matches!(
        world.rules().answer(&side.live, &viewer, &command).await,
        Some(Ok(_))
    ) {
        assert!(Instant::now() < deadline, "a card in time");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The whole way of a start that the person did not ask for: its call finds the card that stands
/// in the conversation, and what they press on it decides.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_person_presses_on_the_card_of_the_call_decides() {
    for is_started in [true, false] {
        let world = World::with(&ALL);
        let parent = world.open(Antigravity, PARENT, None).await;
        parent.starts_a_turn();
        let mut input = asks_for_one(Some(Claude));
        input["isAsked"] = json!(false);
        let mut other = input.clone();
        other["title"] = json!("Logout");
        let starts = &parent.live.calls.starts;
        let (item, ()) = tokio::join!(starts.take(&input), async {
            draws(&parent, "call-1", &other).await;
            draws(&parent, "call-2", &input).await;
        });
        let item = item.expect("its card");
        assert_eq!(item, "call-2");

        let kind = AppRequestKind::StartSession;
        let asked = world.rules().call(&parent.live, &item, kind, Some(input));
        let goes_on = async {
            chooses(&world, &parent, &item, is_started).await;
            if !is_started {
                return None;
            }
            let session = parent.live.chat().session;
            let is_its =
                |live: &Arc<Live>| live.runner.status().borrow().parent.as_ref() == Some(&session);
            let found = || world.service.lives().into_iter().find(is_its);
            Some(world.up(until("a sub-session", found).await, CHILD))
        };
        let (told, child) = tokio::join!(asked, goes_on);
        let told = told.expect("an answer");
        let came = SubSessionOutcome::of_label(&told.label.expect("for its card"));
        assert_eq!(came.expect("what came of it").is_started, is_started);
        match child {
            Some(child) => {
                assert_eq!(told.answers["id"], json!(child.live.chat().session));
                child.takes("Fix the login page").await;
            }
            None => assert_eq!(world.service.lives().len(), 1, "nothing opened"),
        }
    }
}

/// Why it does not begin is told by its runner alone, once it was opened: the model hears it, the
/// card says it, and nothing of it is left behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_does_not_begin_says_why() {
    let refused = |code| ApiError::new(code, "no").with_param("provider", Antigravity.name());
    let at = |code| refused(code).with_param("resetsAt", ROOM_AGAIN);
    for (error, refusal, begins) in [
        (
            refused(ErrorCode::ProviderNotInstalled),
            SubSessionRefusal::NotInstalled,
            "Antigravity is not installed in this account yet",
        ),
        (
            refused(ErrorCode::ProviderSignedOut),
            SubSessionRefusal::SignedOut,
            "Antigravity is not signed in in this account",
        ),
        (
            refused(ErrorCode::ProviderKeyRefused),
            SubSessionRefusal::KeyRefused,
            "The key kept for Antigravity in this account was refused",
        ),
        (
            refused(ErrorCode::ProviderSuspended),
            SubSessionRefusal::Suspended,
            "Antigravity was switched off by its provider",
        ),
        (
            at(ErrorCode::ProviderQuotaReached),
            SubSessionRefusal::NearLimit,
            "Antigravity has nearly used up its limits in this account and has room again at \
             2026-12-26T00:00:00Z.",
        ),
        (
            refused(ErrorCode::ChatLimitReached).with_param("limit", 2),
            SubSessionRefusal::ProviderLimit,
            "Antigravity runs at most 2 conversations at once in this account",
        ),
        (
            refused(ErrorCode::ProviderFolderNotTrusted),
            SubSessionRefusal::FolderNotTrusted,
            "The person has not said yet that Antigravity may work in that folder.",
        ),
        (
            refused(ErrorCode::ProviderSettingsBroken),
            SubSessionRefusal::ServerFailed,
            "Antigravity does not start in this account",
        ),
    ] {
        // Its own kind as well: the one that asks runs, and still another may find no room.
        for own in [Claude, Antigravity] {
            let world = World::with(&ALL);
            let parent = world.open(own, PARENT, None).await;
            let ask = "Hand the login page to the other one";
            parent.is_told_by_the_person(world.rules(), ask).await;
            let ends = |live: Arc<Live>| {
                let script = world.runners.conversation(&live.host.id);
                script.expect("its script").not_begun(error.clone());
            };
            let agent = Some(Antigravity);
            let (told, ()) = world.starts_one(&parent, agent, ends).await;
            assert_eq!(told.decision, Decision::Deny, "{told:?}");
            let why = told.message.expect("why");
            assert!(why.starts_with(begins), "{why}");
            let card = SubSessionOutcome::of_label(&told.label.expect("for its card"));
            let card = card.expect("what came of it");
            assert_eq!(card.refusal, Some(refusal));
            let is_full = refusal == SubSessionRefusal::ProviderLimit;
            assert_eq!(card.limit, is_full.then_some(2));
            // The service lets go of it a moment after its end.
            let is_gone = || (world.service.lives().len() == 1).then_some(());
            until("nothing left behind", is_gone).await;
        }
    }
}

/// It opens in the mode of the one that asked, never in what its account's settings say.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_may_do_no_more_than_the_one_that_asked() {
    let world = World::with(&ALL);
    let parent = world.open(Claude, PARENT, None).await;
    let mode = cm_chat_proto::PermissionModeId::Plan;
    parent.script.runs_with(mode, "a-model-of-its-own", "high");
    let ask = "Hand the login page to the other one";
    parent.is_told_by_the_person(world.rules(), ask).await;
    let (told, child) = world.starts(&parent, Some(Antigravity)).await;
    assert_eq!(told.decision, Decision::Allow, "{told:?}");
    let with = child.script.started_with();
    assert_eq!(with["mode"], json!(mode));
    let picked = (&with["model"], &with["effort"]);
    assert_eq!(picked, (&json!(null), &json!(null)));
}
