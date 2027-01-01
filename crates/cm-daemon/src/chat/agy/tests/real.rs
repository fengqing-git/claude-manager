//! The runner over the real relay and keeper (`apps/desktop/guest/agy`), opened as the daemon opens
//! them, in a simulated account whose Linux is this one, with a stand-in for `agy`. What the
//! official one does with them is tried on the test bed (`docs/agy.md`).

use std::fs::File;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command as Run;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use cm_model::SessionId;
use cm_proto::chat::{ChatAction, SendWhen, Timestamp};
use cm_proto::{ApiError, ChatHostRole, ClientKind, ErrorCode, Program, SessionKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

use super::agy::piece;
use super::rig::{Rig, Talk, comes_to, new};
use crate::chat::handle::{RoleOpener, RoleSpec};
use crate::chat_host::{HeldStart, Host, Owned, start_owned};
use crate::instance::{InstanceHandle, InstanceRegistry, SessionOpen, fixtures};
use crate::runtime::SessionRequest;

/// A home and a folder to work in, and the relays that run there.
struct Guest {
    /// Short: a socket's path has to fit in some 100 bytes.
    folder: TempDir,
    _accounts: InstanceRegistry,
    account: InstanceHandle,
    /// Ends each relay as a channel that breaks does.
    breaks: Mutex<Vec<CancellationToken>>,
    /// None opens until then.
    is_away: AtomicBool,
}

fn write_program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl Guest {
    fn new() -> Self {
        let folder = tempfile::Builder::new()
            .prefix("a")
            .tempdir_in("/tmp")
            .unwrap();
        let accounts = fixtures::registry(folder.path());
        let account = accounts.spawn(fixtures::instance());
        let guest = Self {
            folder,
            _accounts: accounts,
            account,
            breaks: Mutex::default(),
            is_away: AtomicBool::default(),
        };
        let settings = guest.home().join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::create_dir_all(guest.work()).unwrap();
        let trusted = serde_json::json!({ "trustedWorkspaces": [guest.work()] });
        std::fs::write(settings.join("settings.json"), trusted.to_string()).unwrap();
        write_program(&guest.path("agy"), include_str!("stand_in_agy.py"));
        guest
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().canonicalize().unwrap().join(name)
    }

    fn home(&self) -> PathBuf {
        self.path("h")
    }

    fn work(&self) -> PathBuf {
        self.path("w")
    }

    /// What reads the relay's program, and has it look for some of its files here.
    fn loader(&self) -> String {
        let places = json!({ "LAUNCHER": self.path("agy"), "KEY_FILE": self.path("key") });
        format!(
            r#"import json, re, sys
source = json.loads(sys.stdin.buffer.readline(1 << 22))
for name, place in {places}.items():
    source = re.sub(f"(?m)^{{name}} = .*$", lambda _: f"{{name}} = {{place!r}}", source)
exec(compile(source, "relay", "exec"))"#
        )
    }

    /// How many were opened since the ways broke last.
    fn relays(&self) -> usize {
        self.breaks.lock().unwrap().len()
    }

    fn break_ways(&self) {
        for relay in self.breaks.lock().unwrap().drain(..) {
            relay.cancel();
        }
    }

    fn is_away(&self, is_away: bool) {
        self.is_away.store(is_away, Ordering::Relaxed);
        if is_away {
            self.break_ways();
        }
    }

    fn agys(&self, path: &str) -> PathBuf {
        self.home().join(".gemini/antigravity-cli").join(path)
    }

    /// Somebody's own `agy` has `session` open, until that is dropped.
    fn opens_in_terminal(&self, session: &str) -> File {
        std::fs::create_dir_all(self.agys("presence")).unwrap();
        let lock = File::create(self.agys(&format!("presence/{session}.lock"))).unwrap();
        lock.lock().unwrap();
        lock
    }

    /// Somebody's own `agy` says something in `session`, and is answered; it is closed by then.
    fn talks_in_terminal(&self, session: &str) {
        let path = self.agys("conversations").join(session);
        let mut past: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut record = String::new();
        for (kind, words, row) in [
            ("user_message_chunk", "from a terminal", "USER_INPUT"),
            ("agent_message_chunk", "In a terminal.", "PLANNER_RESPONSE"),
        ] {
            let mut told = piece(kind, words);
            let past = past.as_array_mut().unwrap();
            told["messageId"] = format!("step-{}", past.len() + 100).into();
            past.push(told);
            let now = Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
            let content = format!("<USER_REQUEST>\n{words}\n</USER_REQUEST>");
            let row = json!({ "type": row, "created_at": now, "content": content });
            record += &format!("{row}\n");
        }
        std::fs::write(&path, past.to_string()).unwrap();
        let path = self.agys(&format!(
            "brain/{session}/.system_generated/logs/transcript.jsonl"
        ));
        let mut file = File::options().append(true).open(path).unwrap();
        file.write_all(record.as_bytes()).unwrap();
    }
}

#[async_trait]
impl RoleOpener for Guest {
    async fn open(
        &self,
        host: &Arc<Host>,
        role: ChatHostRole,
        spec: RoleSpec,
    ) -> Result<Owned, ApiError> {
        let Program::Shell {
            argv: Some(mut argv),
        } = spec.program
        else {
            panic!("a relay is a program of its own");
        };
        *argv.last_mut().unwrap() = self.loader();
        while self.is_away.load(Ordering::Relaxed) {
            sleep(Duration::from_millis(20)).await;
        }
        let own = [("HOME", self.home().display().to_string())];
        let request = SessionRequest {
            program: Program::Shell { argv: Some(argv) },
            cwd: host.cwd.clone(),
            tty: None,
            env: spec.env,
            is_command_line: false,
            is_team_task: false,
            task_tools: None,
            lead_tools: None,
            task_env: own.map(|(name, value)| (name.to_owned(), value)).into(),
            engine: spec.engine,
        };
        let start = HeldStart {
            handle: self.account.clone(),
            open: SessionOpen {
                id: SessionId::generate(),
                request,
                kind: SessionKind::Shell,
                client: ClientKind::Gui,
                origin: "Claude Manager".to_owned(),
            },
            clipboard: spec.clipboard,
            sub_session: None,
            record: None,
        };
        let owned = start_owned(Arc::clone(host), role, start)?;
        self.breaks.lock().unwrap().push(owned.stop.clone());
        Ok(owned)
    }
}

/// Far less than anybody waits for a program that does not end.
const AT_ONCE: Duration = Duration::from_secs(15);

/// How many still wait those `seconds`, a number no other test takes.
fn sleeping(seconds: u32) -> usize {
    let said = cm_platform::std_child_output(Run::new("ps").args(["-eo", "stat,args"])).unwrap();
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let is_one =
        |line: &&str| line.ends_with(&format!("sleep {seconds}")) && !line.starts_with('Z');
    said.lines().filter(is_one).count()
}

async fn started(guest: &Arc<Guest>) -> (Rig, Talk) {
    let rig = Rig::over(Arc::clone(guest) as Arc<dyn RoleOpener>);
    let talk = rig.start_at(guest.work().to_str().unwrap(), new());
    talk.is_open().await;
    (rig, talk)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_goes_through_the_real_relay_and_back() {
    let guest = Arc::new(Guest::new());
    let (_rig, talk) = started(&guest).await;
    talk.say("k1", "hello").await;
    let words = talk.after(1).await;
    assert_eq!(
        words,
        ["person: hello", "agy: You said: hello", "end: Done"]
    );
    talk.runner.close().await;
    talk.runner.finished().await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(guest.relays(), 1, "its keeper said that it is over");
}

/// Each word comes once, however often the way breaks.
#[tokio::test(flavor = "multi_thread")]
async fn a_way_that_breaks_loses_no_word_and_says_none_twice() {
    let guest = Arc::new(Guest::new());
    let (_rig, talk) = started(&guest).await;
    talk.say("k1", "count 1500").await;
    for _ in 0..3 {
        sleep(Duration::from_millis(400)).await;
        guest.break_ways();
    }
    let words = talk.after(1).await;
    let counted: String = (0..1500).map(|index| format!("{index} ")).collect();
    assert_eq!(words[1].trim_end(), format!("agy: {counted}").trim_end());
    talk.runner.close().await;
}

async fn into_the_turn(talk: &Talk, key: &str, text: &str) {
    let action = ChatAction::Send {
        text: text.to_owned(),
        images: Vec::new(),
        when: SendWhen::NextStep,
    };
    talk.act(key, action, Vec::new()).await.unwrap();
}

/// A turn ends while the way is broken, and somebody speaks in a terminal behind it. The one who
/// answers next knows of that, whether the message was for that turn or came after it.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_said_in_a_terminal_as_the_way_was_broken_is_known() {
    for is_into_it in [true, false] {
        let guest = Arc::new(Guest::new());
        let (_rig, talk) = started(&guest).await;
        talk.say("k1", "work 1").await;
        talk.has("Bash: Running").await;
        guest.is_away(true);
        if is_into_it {
            into_the_turn(&talk, "k2", "again").await;
        }
        sleep(Duration::from_millis(1500)).await;
        guest.talks_in_terminal(&talk.now().chat.session);
        guest.is_away(false);
        if !is_into_it {
            talk.after(1).await;
            talk.say("k2", "again").await;
        }
        let words = talk.has("agy: You said: again").await;
        let said = |words: &&String| words.starts_with("person") || words.starts_with("agy");
        let words: Vec<_> = words.iter().filter(said).collect();
        assert_eq!(
            words,
            [
                "person: work 1",
                "agy: It is made.",
                "person: from a terminal",
                "agy: In a terminal.",
                "person: again",
                "agy: You said: again",
            ],
            "{is_into_it}"
        );
        talk.runner.close().await;
    }
}

/// It may say something there at any time, of which this one would know nothing.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_goes_into_a_turn_that_ended_as_a_terminal_opened() {
    let guest = Arc::new(Guest::new());
    let (rig, talk) = started(&guest).await;
    talk.say("k1", "work 1").await;
    talk.has("Bash: Running").await;
    let session = talk.now().chat.session;
    guest.is_away(true);
    into_the_turn(&talk, "k2", "again").await;
    sleep(Duration::from_millis(1500)).await;
    let lock = guest.opens_in_terminal(&session);
    rig.terminals.have(&[&session]);
    guest.is_away(false);
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::ConversationInUse));
    let saved = talk.saved(|saved| !saved.queue.is_empty()).await;
    assert_eq!(saved.queue[0].text, "again");
    let kept = std::fs::read_to_string(guest.agys("conversations").join(&session)).unwrap();
    assert!(!kept.contains("again"));
    drop(lock);
}

/// Whoever speaks there next would do so over it. The turn goes on, and the message goes behind it.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_said_into_a_turn_waits_as_a_terminal_has_it_open() {
    let guest = Arc::new(Guest::new());
    let (_rig, talk) = started(&guest).await;
    talk.say("k1", "work 4").await;
    talk.has("Bash: Running").await;
    let lock = guest.opens_in_terminal(&talk.now().chat.session);
    into_the_turn(&talk, "k2", "again").await;
    sleep(Duration::from_secs(1)).await;
    drop(lock);
    let words = talk.after(2).await;
    let words: Vec<_> = words
        .iter()
        .filter(|words| !words.starts_with("Bash"))
        .collect();
    assert_eq!(
        words,
        [
            "person: work 4",
            "agy: It is made.",
            "end: Done",
            "person: again",
            "agy: You said: again",
            "end: Done",
        ]
    );
    assert_eq!(guest.relays(), 1);
    talk.runner.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn all_it_ran_ends_with_the_conversation() {
    const SECONDS: u32 = 7_654_321;
    let guest = Arc::new(Guest::new());
    let (_rig, talk) = started(&guest).await;
    talk.say("k1", &format!("behind {SECONDS}")).await;
    talk.after(1).await;
    assert_eq!(sleeping(SECONDS), 1);
    guest.break_ways();
    talk.has("end: Done").await;
    assert_eq!(sleeping(SECONDS), 1, "only the way broke");
    talk.runner.close().await;
    talk.runner.finished().await;
    comes_to(|| sleeping(SECONDS) == 0).await;
}

/// One that runs keeps its sign-in time and again, which would bring back who is signed out.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_is_signed_out_is_not_signed_in_again_by_what_still_ran() {
    for (words, is_amid) in [("hello", false), ("count 100000", true)] {
        let guest = Arc::new(Guest::new());
        let (rig, talk) = started(&guest).await;
        let kept = guest.home().join("sign-in");
        talk.say("k1", words).await;
        if is_amid {
            sleep(Duration::from_millis(500)).await;
        } else {
            talk.after(1).await;
        }
        comes_to(|| kept.exists()).await;
        // As `crate::providers::end_conversations` does.
        talk.host().end_for_desktop();
        talk.host().until_ended().await;
        let began = Instant::now();
        rig.until_none_runs().await;
        assert!(began.elapsed() < AT_ONCE, "{words}");
        std::fs::remove_file(&kept).unwrap();
        sleep(Duration::from_millis(500)).await;
        assert!(!kept.exists(), "{words}");
    }
}

/// The next conversation has the place of one that ended with its program still at work.
#[tokio::test(flavor = "multi_thread")]
async fn what_still_ran_does_not_keep_its_place() {
    let guest = Arc::new(Guest::new());
    let (rig, talk) = started(&guest).await;
    rig.accounts.have_limit(1);
    talk.say("k1", "count 100000").await;
    sleep(Duration::from_millis(500)).await;
    talk.host().end_for_desktop();
    talk.host().until_ended().await;
    let began = Instant::now();
    let next = rig.start_at(guest.work().to_str().unwrap(), new());
    next.is_open().await;
    assert!(began.elapsed() < AT_ONCE);
    next.runner.close().await;
}

/// Nothing ran in a folder nobody has said yes to yet, so nothing is there to be ended.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_never_began_leaves_nothing_to_end() {
    let guest = Arc::new(Guest::new());
    let rig = Rig::over(Arc::clone(&guest) as Arc<dyn RoleOpener>);
    let elsewhere = guest.home();
    let talk = rig.start_at(elsewhere.to_str().unwrap(), new());
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::ProviderFolderNotTrusted));
    sleep(Duration::from_secs(3)).await;
    assert_eq!(guest.relays(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_made_room_goes_on_where_it_was() {
    let guest = Arc::new(Guest::new());
    let rig = Rig::over(Arc::clone(&guest) as Arc<dyn RoleOpener>);
    rig.accounts.have_limit(1);
    let work = guest.work();
    let mut talks = Vec::new();
    for _ in 0..2 {
        let talk = rig.start_at(work.to_str().unwrap(), new());
        talk.is_open().await;
        talks.push(talk);
    }
    for turn in 1..3 {
        for (at, talk) in talks.iter().enumerate() {
            talk.say(&format!("k{turn}"), &format!("{at} {turn}")).await;
            let words = talk.after(turn).await;
            assert_eq!(
                words[words.len() - 2],
                format!("agy: You said: {at} {turn}")
            );
        }
    }
    for talk in &talks {
        talk.runner.close().await;
    }
}
