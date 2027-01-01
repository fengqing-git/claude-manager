//! What is said goes to `agy` and what it does comes back, and what this app keeps of that.

use std::time::Duration;

use cm_proto::ProviderSignIn;
use cm_proto::chat::{
    ChatAction, ChatEvent, ChatEventBody, ChatImage, ConversationState, ImageType, ItemBody,
    OpenChat, PermissionDecision, SendWhen,
};
use pretty_assertions::assert_eq;
use tokio::time::{Instant, timeout};

use super::agy::GONE_MODEL;
use super::rig::{Rig, STAND_IN, comes_to, config, new, patience, words};
use crate::chat::persist::SavedConversation;
use crate::chat::runners::{DeliveredImage, LaunchStart, RunnerEvent};
use crate::providers::accounts::ProviderNews;

const HELLO: [&str; 3] = ["person: hello", "agy: You said: hello", "end: Done"];

pub(super) fn png(id: &str) -> DeliveredImage {
    let bytes = b"\x89PNG\r\n\x1a\nand no more".to_vec();
    DeliveredImage {
        image: ChatImage {
            id: id.to_owned(),
            media_type: ImageType::Png,
            bytes: bytes.len() as u32,
            thumbnail: None,
        },
        bytes,
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_goes_and_its_answer_comes() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hello").await;
    assert_eq!(talk.after(1).await, HELLO);
    let status = talk.now();
    assert_eq!(status.status.state, ConversationState::Idle);
    assert_ne!(status.chat.session, STAND_IN, "`agy` named it");
    assert_eq!(rig.linux.wants(), ["new"]);
    let init = &rig.linux.inits()[0];
    assert_eq!(
        (init["chat"].as_str(), init.get("session")),
        (Some(talk.host().id.as_str()), None)
    );
    // The mode is said each time: the account's own would be another one.
    let modes = rig.linux.asked("session/set_mode");
    assert_eq!(modes.len(), 1);
    assert_eq!(rig.accounts.quota_needed(), 1);
    assert!(rig.accounts.have_heard().contains(&ProviderNews::Worked));
}

/// Whoever waits for that hears of it, though `agy` says nothing more.
#[tokio::test(start_paused = true)]
async fn that_it_is_open_is_told_at_once() {
    let rig = Rig::new();
    let began = Instant::now();
    let talk = rig.start(new());
    talk.is_open().await;
    assert!(began.elapsed() < Duration::from_secs(5));
}

/// Whoever reads it as the first word shows finds it in the list and on the disk.
#[tokio::test(start_paused = true)]
async fn it_is_written_down_before_anybody_is_shown_a_word() {
    let rig = Rig::new();
    let talk = rig.start(new());
    let request = OpenChat {
        chat: talk.now().chat,
        epoch: None,
        after: None,
    };
    let mut events = talk.runner.open(request).await.unwrap().events;
    let is_said = |event: &ChatEvent| match &event.body {
        ChatEventBody::ItemAdded { item } => {
            matches!(&item.body, ItemBody::User { text, .. } if text == "hello there")
        }
        _ => false,
    };
    let sees = async {
        let mut is_named = false;
        loop {
            match timeout(patience(), events.recv()).await.unwrap().unwrap() {
                RunnerEvent::Named { stand_in, chat } => {
                    assert_eq!(stand_in.session, STAND_IN);
                    is_named = true;
                    assert!(rig.kept(&chat.session).contains("\"cwd\""));
                }
                // The queue may show it before that: it is no part of the conversation yet.
                RunnerEvent::Events { chat, events } if events.iter().any(is_said) => {
                    assert!(is_named);
                    let listed = rig.listed.all();
                    assert_eq!(listed[0].conversation, chat.session);
                    assert!(rig.kept(&chat.session).contains("\"said\""));
                    break;
                }
                _ => {}
            }
        }
    };
    // Who says it hears back once all of that is done, too late to see what came first.
    tokio::join!(talk.say("k1", "hello there"), sees);
    talk.after(1).await;
    let listed = rig.listed.all();
    let last = listed.last().unwrap();
    assert_eq!(last.preview.as_deref(), Some("hello there"));
    assert!(last.updated_at >= listed[0].updated_at);
}

/// The key of a service of the person's own looks like nothing in particular, and only Linux has
/// it: the list gets the first words from there.
#[tokio::test(start_paused = true)]
async fn the_first_words_are_not_listed_where_nobody_here_knows_the_key() {
    let rig = Rig::new();
    let key = |host: Option<&str>| ProviderSignIn::ApiKey {
        host: host.map(str::to_owned),
    };
    for (sign_in, preview) in [
        (key(Some("llm.example.com")), None),
        (key(None), Some("why is my-own-key refused")),
    ] {
        rig.accounts.are_signed_in(rig.account, sign_in);
        let talk = rig.start(new());
        talk.say("k1", "why is my-own-key refused").await;
        talk.after(1).await;
        let listed = rig.listed.all();
        assert_eq!(listed.last().unwrap().preview.as_deref(), preview);
    }
}

/// `agy` names it only behind its first turn, and nothing may ever be said in it again.
#[tokio::test(start_paused = true)]
async fn its_name_is_in_the_list_as_soon_as_it_has_one() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "name it").await;
    talk.until(|status| status.title == "A name").await;
    let listed = rig.listed.all();
    let [.., before, last] = &listed[..] else {
        panic!("not listed");
    };
    assert_eq!(last.title.as_deref(), Some("A name"));
    assert_eq!(last.updated_at, before.updated_at);
}

#[tokio::test(start_paused = true)]
async fn a_command_runs_once_the_person_says_yes() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "ask first").await;
    talk.decide("k2", PermissionDecision::Allow, None).await;
    let words = talk.after(1).await;
    assert!(words.contains(&"asked: Allow".to_owned()), "{words:?}");
    assert!(words.contains(&"agy: Made.".to_owned()), "{words:?}");
    let answers = rig.linux.given();
    let answer = answers
        .iter()
        .find(|line| line.get("result").is_some())
        .unwrap();
    assert_eq!(answer["result"]["outcome"]["optionId"], "allow");
}

/// `agy` takes no words with a no: they go as a message of their own.
#[tokio::test(start_paused = true)]
async fn a_no_with_a_reason_tells_the_reason() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "ask first").await;
    talk.decide("k2", PermissionDecision::Deny, Some("not in this folder"))
        .await;
    talk.shows(|_| (rig.linux.prompts().len() == 2).then_some(()))
        .await;
    let answers = rig.linux.given();
    let answer = answers
        .iter()
        .find(|line| line.get("result").is_some())
        .unwrap();
    assert_eq!(answer["result"]["outcome"]["optionId"], "deny");
    assert!(rig.linux.prompts()[1].contains("not in this folder"));
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_the_turn_and_the_next_goes() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has("agy: Working on it.…").await;
    talk.stop("k2").await;
    talk.after(1).await;
    talk.say("k3", "hello").await;
    let words = talk.after(2).await;
    assert_eq!(words[words.len() - 3..], HELLO);
    assert_eq!(rig.linux.asked("session/cancel").len(), 1);
}

/// `agy` retries by itself for ever, and does not hear a stop either.
#[tokio::test(start_paused = true)]
async fn one_that_does_not_stop_is_ended() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has("agy: Working on it.…").await;
    rig.linux.is_deaf();
    let began = tokio::time::Instant::now();
    talk.stop("k2").await;
    talk.until(|status| status.ended.is_some()).await;
    let took = began.elapsed();
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
    comes_to(|| rig.linux.running() == 0).await;
}

#[tokio::test(start_paused = true)]
async fn a_picture_goes_in_the_line_and_is_kept() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say_with("k1", "look", vec![png("1")]).await;
    let words = talk.after(1).await;
    assert_eq!(words[0], "person: look (+1)");
    let prompts = rig.linux.asked("session/prompt");
    let image = &prompts[0]["params"]["prompt"][1];
    assert_eq!(
        (&image["type"], &image["mimeType"]),
        (&"image".into(), &"image/png".into())
    );
    assert!(image["data"].as_str().unwrap().starts_with("iVBORw"));

    // `agy` tells of none again: who looks at the past has it from here.
    let session = talk.now().chat.session;
    assert_eq!(rig.picture(&session, "1"), Some(png("1").bytes));
    talk.runner.close().await;
    talk.runner.finished().await;
    let start = LaunchStart::Resume {
        session: session.clone(),
    };
    let again = rig.start(config(start));
    let words = again.has("agy: You said: look").await;
    assert_eq!(words[0], "person: look (+1)");
    assert_eq!(rig.picture(&session, "1"), Some(png("1").bytes));
}

#[tokio::test(start_paused = true)]
async fn one_that_is_taken_up_shows_what_was_said_and_when() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say_with("k1", "look", vec![png("1")]).await;
    talk.after(1).await;
    let (session, before) = (talk.now().chat.session, talk.snapshot().await);
    talk.runner.close().await;
    talk.runner.finished().await;
    assert_eq!(rig.linux.running(), 0);

    let again = rig.start(config(LaunchStart::Resume {
        session: session.clone(),
    }));
    let status = again.is_open().await;
    assert_eq!(status.chat.session, session);
    let after = again.snapshot().await;
    assert_eq!(words(&after), words(&before));
    // It was handed over a moment before `agy` said it back.
    let (kept, shown) = (after.items[0].at, before.items[0].at);
    assert!(kept.duration_since(shown).abs() < jiff::SignedDuration::from_secs(1));
    assert_eq!(after.items[0].id, before.items[0].id);
    assert_eq!(rig.linux.prompts(), ["look"], "nothing goes by itself");
    again.say("k2", "hello").await;
    let words = again.after(2).await;
    assert_eq!(words[words.len() - 3..], HELLO);
}

#[tokio::test(start_paused = true)]
async fn a_fork_goes_its_own_way() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    let fork = rig.start(config(LaunchStart::Fork {
        session: session.clone(),
    }));
    fork.is_open().await;
    fork.say("k1", "and now").await;
    let words = fork.after(2).await;
    assert_eq!(words[..3], HELLO);
    assert_eq!(
        words[3..],
        ["person: and now", "agy: You said: and now", "end: Done"]
    );
    assert_ne!(fork.now().chat.session, session);
    assert_eq!(talk.after(1).await, HELLO, "the other is as it was");
    let listed: Vec<String> = rig
        .listed
        .all()
        .into_iter()
        .map(|one| one.conversation)
        .collect();
    assert!(listed.contains(&fork.now().chat.session));
}

/// It was named, and `agy` kept nothing as nothing was said.
#[tokio::test(start_paused = true)]
async fn one_nothing_was_said_in_begins_anew() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.is_open().await;
    let named = talk.now().chat.session;
    talk.runner.close().await;
    talk.runner.finished().await;
    let mut anew = new();
    anew.named = Some(named.clone());
    let again = rig.start(anew);
    again.say("k1", "hello").await;
    assert_eq!(again.after(1).await, HELLO);
    assert_ne!(again.now().chat.session, named);
    assert_eq!(rig.linux.asked("session/new").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn what_waits_is_in_the_record_of_the_conversation() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has("agy: Working on it.…").await;
    let action = ChatAction::Send {
        text: "and then this".to_owned(),
        images: Vec::new(),
        when: SendWhen::Queue,
    };
    talk.act("k2", action, Vec::new()).await.unwrap();
    // The one before waited too, until its program was there.
    let has_it = |saved: &SavedConversation| {
        let last = saved.queue.last();
        last.is_some_and(|last| last.text == "and then this")
    };
    talk.saved(has_it).await;
}

/// With another way to sign in the account has other models.
#[tokio::test(start_paused = true)]
async fn a_model_that_is_gone_gives_way_and_is_not_asked_for_again() {
    let rig = Rig::new();
    let mut config = new();
    config.launch.model = Some(GONE_MODEL.to_owned());
    let talk = rig.start(config);
    talk.say("k1", "hello").await;
    talk.has("agy: You said: hello").await;
    assert_eq!(talk.now().running.model, None);
    let saved = talk.saved(|saved| saved.resume.is_some()).await;
    let next = saved.resume_config().unwrap();
    assert_eq!(next.launch.model, None);
    talk.runner.close().await;
    talk.runner.finished().await;
    let again = rig.start(next);
    again.say("k2", "again").await;
    again.has("agy: You said: again").await;
    let asked = rig.linux.asked("session/set_config_option").into_iter();
    let asked = asked.filter(|line| line["params"]["value"] == GONE_MODEL);
    assert_eq!(asked.count(), 1);
}
