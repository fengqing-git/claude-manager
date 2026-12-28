//! Who asks what a conversation waits on the person for: its agent, or the daemon itself, whose
//! card after ten counts as one question in the lists as an agent's does.

use cm_chat_proto::{ChatListEntry, ChatNeed};
use cm_remote::api::{NotificationPrefs, PhoneCapabilities};
use cm_remote::{ComputerId, PushMessage, PushTarget, PushTrigger};
use pretty_assertions::assert_eq;

use super::*;
use crate::chat::sub_sessions::exchange_card;
use crate::chat::sub_sessions::pairs::Asking;
use crate::remote::api::machine::daemon::DaemonMachine;
use crate::remote::api::{Chats, ServiceChats};

const ONE_QUESTION: ChatNeed = ChatNeed::Questions { count: 1 };

impl World {
    /// The conversations as a phone's lists ask for them.
    fn for_phones(&self) -> ServiceChats {
        let machine = Arc::new(DaemonMachine::new("Studio".to_owned()));
        ServiceChats::new(Arc::clone(&self.service), machine, watch::channel(0).1)
    }

    /// `side` in the lists.
    fn listed(&self, side: &Side) -> ChatListEntry {
        let chat = side.live.chat();
        let mut live = self.service.live_list(chat.instance).into_iter();
        live.find(|entry| entry.chat == chat).expect("it is live")
    }

    /// The same, once it is listed as `is_so` has it.
    async fn listed_once(
        &self,
        side: &Side,
        what: &str,
        is_so: impl Fn(&ChatListEntry) -> bool,
    ) -> ChatListEntry {
        until(what, || Some(self.listed(side)).filter(&is_so)).await
    }
}

fn asks_the_person(id: &str, kind: &str, tool: &str, input: &Value) -> Value {
    json!({"type": "permission", "id": id, "kind": kind, "tool": tool, "input": input,
        "canRemember": false})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemon_asks_by_itself_only_while_no_agent_does() {
    for (own, other) in [(Codex, Claude), (Claude, Codex)] {
        let world = World::with(&[Claude, Codex]);
        let chats = world.for_phones();
        let asks_itself = |entry: &ChatListEntry| chats.asks_itself(entry);
        // Taken up again, each goes by its own id from the start, and is in the lists by it.
        let parent = world.runs(own, resumed(PARENT), None).await;
        let parent = world.up(parent, PARENT);
        let child = world.opens_again(other, CHILD).await;
        world.after_ten(&parent, &child).await;
        assert!(!asks_itself(&world.listed(&parent)), "nothing is asked");

        assert_eq!(world.goes(&parent, &child, "the eleventh"), Fate::Held);
        let card = world.card_in(&parent).await;
        let is_one = |entry: &ChatListEntry| entry.need == Some(ONE_QUESTION);
        let ours = world.listed_once(&parent, "the card", is_one).await;
        assert!(asks_itself(&ours));
        assert!(!asks_itself(&world.listed(&child)), "asked where it began");

        // The agent asks for a command: that is what the lists say now, and it is the agent's,
        // also in an entry of a moment ago.
        let input = json!({"command": "pnpm test"});
        let asked = asks_the_person("a1", "permission", "Bash", &input);
        parent.script.line(asked);
        let is_approval =
            |entry: &ChatListEntry| matches!(entry.need, Some(ChatNeed::Approval { .. }));
        let theirs = world.listed_once(&parent, "the command", is_approval).await;
        assert!(!asks_itself(&theirs));
        parent.ends_its_turn("Never mind.");
        let ours = world.listed_once(&parent, "the card again", is_one).await;
        assert!(asks_itself(&ours));
        assert!(!asks_itself(&theirs), "the need it holds was the agent's");

        // The agent asks a question of its own: as much is asked, by another.
        parent.starts_a_turn();
        let question = json!({"question": "Which one?", "header": "Which", "multiSelect": false,
            "options": [{"label": "A", "description": ""}, {"label": "B", "description": ""}]});
        let input = json!({"questions": [question]});
        let asked = asks_the_person("a2", "question", "AskUserQuestion", &input);
        parent.script.line(asked);
        let is_theirs = |entry: &ChatListEntry| is_one(entry) && !asks_itself(entry);
        let theirs = world.listed_once(&parent, "the question", is_theirs).await;
        assert_ne!(theirs, ours, "so that whoever watches the lists is told");
        parent.ends_its_turn("Never mind.");
        let is_ours = |entry: &ChatListEntry| is_one(entry) && asks_itself(entry);
        world.listed_once(&parent, "the card alone", is_ours).await;

        let done = world.presses(&parent, &card.id, Some("继续"), None).await;
        assert_eq!(done, Ok(ChatCommandResult::Done));
        let is_over = |entry: &ChatListEntry| entry.need.is_none();
        let settled = world.listed_once(&parent, "the answer", is_over).await;
        assert!(!asks_itself(&settled));
    }
}

/// The card's code is what a phone reads in its notification that no agent asks: it goes along
/// whatever the conversation and its sub-session are called.
#[test]
fn a_notification_of_the_card_says_whose_it_is() {
    let capabilities = PhoneCapabilities::all();
    let mut prefs = NotificationPrefs::new("zh-Hans");
    prefs.is_detailed = true;
    for title in ["Login".to_owned(), "修".repeat(200), "\"".repeat(200)] {
        let asking = Asking {
            card: exchange_card::new_id(),
            title: title.clone(),
            agent: Codex,
        };
        let card = exchange_card::card_of(Claude, &asking, CardState::Pending);
        let target = PushTarget {
            computer: ComputerId::from_bytes([1; 16]),
            account: [2; 16],
            conversation: Some([3; 16]),
            provider: cm_proto::provider::wire(Claude),
            title: &title,
            collapse_tag: "Qm9vazEyMzQ1Njc4OTAx",
            created_at_millis: 1_795_000_000_000,
            capabilities: &capabilities,
        };
        let trigger = PushTrigger::Card {
            id: &card.id,
            card: &card.card,
        };
        let line = |_: &PushMessage, _: &str| title.clone();
        let message = PushMessage::build(trigger, &target, &prefs, line)
            .expect("it is of the format")
            .expect("the phone is told");
        let said = message.words.first().expect("by its codes");
        assert_eq!(said.code.as_deref(), Some("sub_session_exchanges"));
        assert_eq!(said.params["title"], title);
    }
}
