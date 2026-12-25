//! What phones without `quickApprove` hear of, word for word as before a Live Activity rang for
//! anything: `older.json` was recorded at e1e77f079, over the same conversation and the same
//! crew. An id or a time that is another one each time stands there by its name. One thing is
//! otherwise, by intent: 允許 no longer stands beside a command that a phone does not show whole
//! and as it is written ([`DENIED`]).

use std::collections::BTreeMap;

use cm_proto::UpdatePairedPhone;
use cm_remote::api::{NotificationKind, NotificationPrefs};
use cm_remote::{DeviceId, Platform, PushCrewNeed, PushKey, PushMessageDetail, PushText};
use serde_json::Value;

use super::whole::{Whole, asks_for};
use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::accounts::NoAccounts;
use crate::remote::live::send::Hurry;
use crate::remote::push::Away;
use crate::remote::relay::frame::server;
use crate::remote::secrets::PhoneId;
use crate::remote::testing::phone::FakePhone;
use crate::remote::testing::server::Alerting;

const RECORDED: &str = include_str!("older.json");
/// Long enough for everything that waits its turn.
const STAGE: u64 = 45;
/// What a phone could allow and no longer can, as it shows something else than what would run, or
/// not all of it. How many said 允許: the notifications of the three phones that show detail, and
/// the Live Activities of two of them, which have room for less.
const DENIED: [(&str, &str, usize); 3] = [
    (TOO_LONG, "for one a letter longer", 3),
    ("cat \u{627} > \u{628}", "for one a screen turns around", 5),
    (
        "rm -rf ./build\u{3164}./src",
        "for one with a blank letter",
        5,
    ),
];
/// With `Bash: ` before it a letter more than a notification has room for.
const TOO_LONG: &str = "cargo test -p app --lib -- a_first_visit_shows_the_list \
    a_second_visit_keeps_its_place the_menu_opens_where_it_was_left the_menu_closes_on_escape \
    a_name_too_long_is_cut_in_the_middle an_empty_list_says_what_to_do_first \
    and_the_last_is_never_seen";

/// The phones of one computer, by what each is told.
struct Phones {
    api: Api,
    of: Vec<(&'static str, DeviceId, PushKeyRing, LiveKey)>,
    pushes: usize,
    /// Ids that are others each time, and what stands for them.
    names: Vec<(String, String)>,
    /// The collapse tags so far.
    tags: Vec<String>,
    shown: BTreeMap<&'static str, Value>,
    stages: BTreeMap<String, Value>,
}

impl Phones {
    fn add(&mut self, name: &'static str, device: DeviceId, key: Option<PushKey>) {
        let key = key.expect("paired");
        let live = LiveKey::derive(&key);
        self.of.push((name, device, PushKeyRing::new(key), live));
    }

    /// Pairs `phone`, which opens one session, so that its pairing lasts, and goes.
    async fn pair(&mut self, name: &'static str, mut phone: FakePhone) -> PhoneId {
        let api = &mut self.api;
        let id = api.harness.pair(&mut api.conn, &mut phone).await;
        api.harness.connect(&mut api.conn, &mut phone).await;
        let gone = server::presence(&[(phone.device, false)]);
        api.conn.send(gone).await;
        self.add(name, phone.device, phone.push_key);
        id
    }

    /// The same, for one that may answer, and use full access if `is_full`.
    async fn pair_to_answer(
        &mut self,
        name: &'static str,
        phone: FakePhone,
        is_full: bool,
    ) -> PhoneId {
        let id = self.pair(name, phone).await;
        let switches = UpdatePairedPhone {
            phone: id.to_string(),
            name: None,
            can_send: None,
            can_answer: Some(true),
            can_use_full_access: Some(is_full),
            can_start_stop: None,
            can_use_terminal: None,
        };
        self.api.harness.remote.set_phone(switches).await.unwrap();
        id
    }

    fn name(&mut self, id: impl Into<String>, name: &str) {
        self.names.push((id.into(), name.to_owned()));
    }

    fn tag(&mut self, collapse_id: &str) -> String {
        let tag = collapse_id.rsplit('.').next().unwrap_or_default();
        let at = self.tags.iter().position(|known| known == tag);
        let at = at.unwrap_or_else(|| {
            self.tags.push(tag.to_owned());
            self.tags.len() - 1
        });
        format!("tag {at}")
    }

    fn named(&self, value: &Value) -> Value {
        let mut text = value.to_string();
        for (id, name) in &self.names {
            text = text.replace(id.as_str(), name);
        }
        serde_json::from_str(&text).expect("JSON")
    }

    /// Lets everything there is to say be said; what each phone got, and in which second, and
    /// what its Live Activity shows then, where that is news.
    async fn passes(&mut self, stage: &str) {
        let mut told: BTreeMap<&'static str, Vec<Value>> = BTreeMap::new();
        for second in 0..STAGE {
            self.api.idle(Duration::from_secs(1)).await;
            let pushes = self.api.harness.server.pushes();
            for push in &pushes[self.pushes..] {
                let mut phones = self.of.iter_mut();
                let (name, _, ring, _) = phones
                    .find(|(_, device, ..)| device.to_string() == push.device)
                    .expect("one of the phones");
                let name = *name;
                let message = ring.open_message(&push.payload).expect("it opens");
                let tag = self.tag(&message.collapse_id);
                let said = json!([
                    second,
                    format!("{:?}", push.kind),
                    push.ttl_seconds,
                    tag,
                    written(&message)
                ]);
                told.entry(name).or_default().push(self.named(&said));
            }
            self.pushes = pushes.len();
        }
        let mut stands = BTreeMap::new();
        for (name, device, _, key) in &self.of {
            let device = device.to_string();
            let lives = self.api.lives();
            let last = lives.iter().rev().find_map(|submission| {
                let mut phones = submission.phones.iter();
                let phone = phones.find(|phone| phone.device == device)?;
                Some((submission, phone.state.as_deref()?))
            });
            if let Some((submission, state)) = last {
                let computer = ComputerId::parse(&submission.computer_id).unwrap();
                let summary = key.open(computer, state).expect("it opens");
                let mut shown = serde_json::to_value(summary).unwrap();
                shown["t"].take();
                for item in shown["i"].as_array_mut().into_iter().flatten() {
                    if item["a"] != TURN_STARTED {
                        item["a"].take();
                    }
                }
                stands.insert(*name, json!([submission.active, submission.urgent, shown]));
            }
        }
        for (name, mut shown) in stands {
            if let Some(tag) = shown[2]["y"]["ans"]["ct"].as_str().map(str::to_owned) {
                shown[2]["y"]["ans"]["ct"] = json!(self.tag(&tag));
            }
            let shown = self.named(&shown);
            if self.shown.get(name) != Some(&shown) {
                self.shown.insert(name, shown.clone());
                told.entry(name).or_default().push(shown);
            }
        }
        let stage = format!("{:02} {stage}", self.stages.len());
        self.stages.insert(stage, json!(told));
    }
}

/// Every part of a notification that an older computer sends.
fn written(message: &PushMessage) -> Value {
    let text = |said: &PushText| json!([said.text, said.is_cut]);
    let id = |id: [u8; 16]| uuid::Uuid::from_bytes(id).to_string();
    let detail = message.detail.as_ref().map(|detail| match detail {
        PushMessageDetail::Command {
            tool,
            command,
            explanation,
        } => json!([text(tool), text(command), text(explanation)]),
        PushMessageDetail::Question { count, first } => json!([count, text(first)]),
        PushMessageDetail::Error { reason } => json!([text(reason)]),
        PushMessageDetail::Line { text: said } => json!([text(said)]),
        newer => panic!("an older computer says no {newer:?}"),
    });
    let crew = message.crew.as_ref().map(|crew| {
        json!({
            "project": crew.project, "goal": crew.goal, "task": crew.task,
            "member": crew.member.as_ref().map(text), "need": crew.need.map(PushCrewNeed::code),
        })
    });
    json!({
        "kind": format!("{:?}", message.kind), "account": id(message.account),
        "conversation": message.conversation.map(id), "provider": message.provider,
        "card": message.card, "title": text(&message.title), "detail": detail,
        "words": message.words, "crew": crew, "fallback": message.fallback,
        "actions": [message.actions.allow, message.actions.deny],
    })
}

const LAST: [&str; 4] = ["crew2", "crew3", "crew4", "codex"];

fn prefs(language: &str, kinds: Vec<NotificationKind>) -> NotificationPrefs {
    NotificationPrefs {
        language: language.to_owned(),
        is_detailed: true,
        kinds,
    }
}

/// Four phones of one computer: an iPhone and an Android phone of the last version before, which
/// said all they can do and have every switch; an iPhone of the first version, with the switches
/// a new phone has; and one that never said a word.
async fn phones(fixture: &Fixture) -> Phones {
    use NotificationKind::{Failed, Finished, NeedsYou};
    let accounts = Arc::new(NoAccounts::default());
    let mut api = connected_at(accounts, Whole::of(fixture), Arc::new(Away)).await;
    api.switches(true, true).await;
    let told = json!(prefs("zh-Hans", vec![NeedsYou, Finished, Failed]));
    api.call("push.setPrefs", told).await.unwrap();
    let asked = json!({"chat": {"protocol": 1}, "features": LAST});
    api.call("computer.get", asked).await.unwrap();
    let (device, key) = (api.phone.device, api.phone.push_key.clone());
    let mut phones = Phones {
        api,
        of: Vec::new(),
        pushes: 0,
        names: Vec::new(),
        tags: Vec::new(),
        shown: BTreeMap::new(),
        stages: BTreeMap::new(),
    };
    phones.add("last", device, key);
    let mut android = FakePhone::new(2);
    android.platform = Platform::Android;
    let android = phones.pair_to_answer("android", android, true).await;
    let notes = Arc::clone(&phones.api.notes);
    notes.set_prefs(android, prefs("ja", vec![NeedsYou, Finished, Failed]));
    notes.set_features(android, LAST.map(str::to_owned).to_vec());
    let first = FakePhone::new(3);
    let first = phones.pair_to_answer("first", first, false).await;
    notes.set_prefs(first, prefs("en", vec![NeedsYou, Finished]));
    phones.pair("silent", FakePhone::new(4)).await;
    phones
}

async fn heard(of: impl FnOnce(&Api)) -> Phones {
    let fixture = fixture().await;
    let mut phones = phones(&fixture).await;
    of(&phones.api);
    let project = fixture.crew.projects().remove(0);
    for member in &project.members {
        if let Some(account) = member.worker.account() {
            phones.name(account.to_string(), &format!("account of {}", member.name));
        }
    }
    phones.name(&fixture.project, "PROJECT");
    phones.name(&fixture.goal, "GOAL");
    phones.passes("the goal works").await;
    phones.api.replies("Reading the tests");
    phones.passes("a conversation replies").await;
    let (longest, _) = TOO_LONG.split_at(TOO_LONG.len() - 1);
    let read = [
        ("pnpm test", "it asks for a command"),
        ("./check.sh", "for a script"),
        ("git status\ngit push", "for two lines"),
        (longest, "for the longest there is room for"),
    ];
    let denied = DENIED.map(|(command, stage, _)| (command, stage));
    for (command, stage) in read.into_iter().chain(denied) {
        phones.api.asks_to_run(command);
        phones.passes(stage).await;
        phones.api.replies("Running the tests");
        phones.passes("it goes on").await;
    }

    let front = fixture.start("Front").await;
    phones.name(&front, "FRONT");
    phones.passes("a task begins").await;
    let ask = json!({"question": "SQLite or Postgres?", "to": "you"});
    fixture.member(&front, "ask", ask).await.unwrap();
    phones.passes("it asks the person").await;
    let codex = fixture.start("Codex").await;
    phones.name(&codex, "CODEX");
    let question = asks_for(&fixture, &codex, "git push origin main").await;
    phones.passes("another one asks for a command").await;
    phones.api.asks_to_run("pnpm lint");
    phones.passes("and so does the conversation").await;
    let answered = fixture.view(&front).await.question.expect("a question").id;
    let answer = json!({"task": front, "question": answered, "answer": "SQLite"});
    phones.api.call("crew.answer", answer).await.unwrap();
    phones.passes("the question is answered").await;
    let approve = json!({"task": codex, "question": question, "approve": true});
    phones.api.call("crew.approve", approve).await.unwrap();
    phones.passes("the command is approved").await;
    let ask = json!({"question": "Ship it on Friday?", "options": ["Yes", "Next week"]});
    fixture.lead("ask_user", ask).await.unwrap();
    phones.passes("the goal asks").await;
    phones.api.tell(ConversationState::Idle, true);
    phones.passes("the conversation ends").await;
    phones
}

/// Takes 允許 off every notification and every Live Activity of one `stage` in `recorded`, and what
/// the activity named for it to answer with. How many had it.
fn without_allow(recorded: &mut Value, stage: &str) -> usize {
    let mut had = 0;
    let stages = recorded.as_object_mut().into_iter().flatten();
    for (_, phones) in stages.filter(|(name, _)| name.ends_with(stage)) {
        let phones = phones.as_object_mut().into_iter().flatten();
        for told in phones.flat_map(|(_, told)| told.as_array_mut().into_iter().flatten()) {
            if told[4]["actions"] == json!([true, true]) {
                told[4]["actions"] = json!([false, true]);
                had += 1;
            }
            if let Some(need) = told.pointer_mut("/2/y")
                && need["act"] == LIVE_ACT_ALLOW | LIVE_ACT_DENY
            {
                need["act"] = json!(LIVE_ACT_DENY);
                need["ans"].as_object_mut().expect("an answer").remove("s");
                had += 1;
            }
        }
    }
    had
}

fn assert_as_before(phones: &Phones) {
    let heard = json!(phones.stages);
    let mut recorded: Value = serde_json::from_str(RECORDED).unwrap_or_default();
    let had_allow = DENIED.map(|(_, stage, _)| without_allow(&mut recorded, stage));
    assert!(
        heard == recorded,
        "differs from what was recorded; what they heard:\n{}",
        serde_json::to_string_pretty(&heard).unwrap()
    );
    assert_eq!(had_allow, DENIED.map(|(.., had)| had));
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_does_not_ring_first_hears_every_word_as_before() {
    assert_as_before(&heard(|_| ()).await);
}

/// Their Live Activities are only quicker to say what came to need the person or went.
#[tokio::test(start_paused = true)]
async fn nor_does_a_server_that_alerts_change_a_word_of_it() {
    let alerts = |api: &Api| api.harness.server.set_alerting(Alerting::TAKEN);
    let phones = heard(alerts).await;
    assert_as_before(&phones);
    let lives = phones.api.lives().into_iter();
    let asked: Vec<Option<Hurry>> = lives
        .flat_map(|sent| sent.phones)
        .map(|phone| phone.hurry)
        .collect();
    assert!(asked.contains(&Some(Hurry::Now)));
    assert!(!asked.contains(&Some(Hurry::Alert)));
}
