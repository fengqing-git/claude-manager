//! Conversations held while a project's folder was away, as on an external disk plugged in after
//! Linux had started: once it is back, they and the earlier ones are all there, each once.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cm_conversations::Route;
use cm_instance::testing::FakeVm;
use cm_instance::{ConversationMove, SessionSharing};
use cm_vm::ShareKey;

use crate::fixture::{Fixture, project};

/// Longer than a folder that is back and what follows take here.
const LIMIT: Duration = Duration::from_secs(30);
const DONE: &str = r#"{"copied":0,"failed":0,"waiting":0,"complete":true}"#;
const EARLIER: &str = "11111111-1111-4111-8111-111111111111";
const SESSION: &str = "22222222-2222-4222-8222-222222222222";

/// An account with one project, on a disk of its own.
struct Account {
    fixture: Fixture,
    folder: PathBuf,
}

impl Account {
    /// Its Linux has not started yet, and this computer has had a conversation in the project.
    async fn new() -> Self {
        let fixture = Fixture::with(|spec| {
            spec.session_sharing = SessionSharing::Conversations(spec.id);
        });
        let fixture = fixture.created().await;
        fixture.hypervisor.os.lock().unwrap().conversation_report = Some(DONE.into());
        let folder = fixture.root.join("disk/app");
        fs::create_dir_all(&folder).unwrap();
        let projects = vec![project(&folder, false)];
        fixture.runtime.set_projects(projects).await.unwrap();
        let account = Self { fixture, folder };
        write(&account.library(), EARLIER, &account.lines(1..=2));
        account
    }

    fn unplug(&self) {
        let root = &self.fixture.root;
        fs::rename(root.join("disk"), root.join("unplugged")).unwrap();
    }

    fn plug_in(&self) {
        let root = &self.fixture.root;
        fs::rename(root.join("unplugged"), root.join("disk")).unwrap();
    }

    /// Claude Code's name for the project.
    fn name(&self) -> String {
        cm_conversations::project_key(self.folder.to_str().unwrap())
    }

    fn library(&self) -> PathBuf {
        let library = self.fixture.root.join("mac-home/.claude/projects");
        library.join(self.name())
    }

    fn own(&self) -> PathBuf {
        let own = self.fixture.instance_dir().join("conversations");
        own.join(self.name())
    }

    /// What the account's own folder held before its conversations went to the library.
    fn backup(&self) -> PathBuf {
        let backup = self.fixture.instance_dir().join("conversations-merged");
        backup.join(self.name())
    }

    fn lines(&self, numbers: impl IntoIterator<Item = u32>) -> String {
        let cwd = self.folder.to_str().unwrap();
        numbers.into_iter().map(|at| line(cwd, at)).collect()
    }

    /// Claude Code in Linux writes to a record by its path, each time anew.
    fn say(&self, session: &str, lines: &str) {
        let project = seen(&self.fixture.hypervisor.last_vm(), &self.name());
        append(&project, session, lines);
    }

    /// What Linux reads in a conversation's record.
    fn read(&self, session: &str) -> Option<String> {
        let project = seen(&self.fixture.hypervisor.last_vm(), &self.name());
        fs::read_to_string(project.join(format!("{session}.jsonl"))).ok()
    }

    fn is_folder_shared(&self) -> bool {
        let vm = self.fixture.hypervisor.last_vm();
        let sets = vm.share_sets.lock().unwrap();
        let last = &sets.last().unwrap().0;
        last.values().any(|dir| dir.host_path == self.folder)
    }

    fn is_settled(&self) -> bool {
        self.fixture.runtime.conversation_move() == Some(ConversationMove::Done)
    }

    async fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let started = tokio::time::Instant::now();
        while !is_so(self) {
            assert!(started.elapsed() < LIMIT, "never: {what}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The folder is back in Linux, and nothing is on its way any more.
    async fn until_back(&self) {
        self.until("the folder is shared", Self::is_folder_shared)
            .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        self.until("the conversations settled", Self::is_settled)
            .await;
    }
}

/// The folder Linux finds a project in, as the file servers place it: the library's when it is
/// in a shared folder and the library has it, else the account's own.
fn seen(vm: &FakeVm, name: &str) -> PathBuf {
    let sets = vm.share_sets.lock().unwrap();
    let share = &sets.last().unwrap().0[&ShareKey::new("conversations").unwrap()];
    let view = share.conversations.as_ref().expect("a conversation view");
    let own = share.host_path.join(name);
    match view.rules.route(name) {
        Route::Library { host_name, .. } => {
            let library = view.library.join(host_name);
            let is_new = !library.exists() && !own.exists();
            if library.is_dir() || is_new {
                library
            } else {
                own
            }
        }
        Route::Private => own,
    }
}

/// One line of a record: it goes on from the one before.
fn line(cwd: &str, number: u32) -> String {
    line_after(cwd, number, number - 1)
}

/// One that goes on from line `parent`; the first from none.
fn line_after(cwd: &str, number: u32, parent: u32) -> String {
    let id = |number: u32| format!("00000000-0000-4000-8000-{number:012}");
    let line = serde_json::json!({
        "type": "user",
        "uuid": id(number),
        "parentUuid": (parent > 0).then(|| id(parent)),
        "cwd": cwd,
        "message": {"role": "user", "content": format!("said {number}")},
    });
    format!("{line}\n")
}

fn write(project: &Path, session: &str, lines: &str) {
    fs::create_dir_all(project).unwrap();
    fs::write(project.join(format!("{session}.jsonl")), lines).unwrap();
}

fn append(project: &Path, session: &str, lines: &str) {
    fs::create_dir_all(project).unwrap();
    let record = project.join(format!("{session}.jsonl"));
    let mut options = fs::OpenOptions::new();
    let mut record = options.append(true).create(true).open(record).unwrap();
    record.write_all(lines.as_bytes()).unwrap();
}

#[tokio::test]
async fn what_was_said_while_the_folder_was_away_is_there_once_it_is_back() {
    let account = Account::new().await;
    account.unplug();
    account.fixture.runtime.ensure_ready().await.unwrap();
    assert!(!account.is_folder_shared());
    account.say(SESSION, &account.lines(1..=3));
    assert_eq!(account.read(EARLIER), None, "its folder is away");

    account.plug_in();
    account
        .until("the folder is shared", Account::is_folder_shared)
        .await;
    // From that moment on: somebody may go on with it right then.
    let said = account.lines(1..=3);
    assert_eq!(account.read(SESSION).as_deref(), Some(said.as_str()));
    account.until_back().await;
    assert_eq!(account.read(SESSION).as_deref(), Some(said.as_str()));
    let earlier = account.lines(1..=2);
    assert_eq!(account.read(EARLIER).as_deref(), Some(earlier.as_str()));

    // It goes on where it was, in the one record there is.
    account.say(SESSION, &account.lines(4..=4));
    let said = account.lines(1..=4);
    assert_eq!(account.read(SESSION).as_deref(), Some(said.as_str()));
    assert!(!account.own().exists(), "no second copy to go on in");
    let kept = fs::read_to_string(account.backup().join(format!("{SESSION}.jsonl")));
    assert_eq!(kept.unwrap(), account.lines(1..=3));
}

/// As it was left by a version that did not bring them together.
#[tokio::test]
async fn conversations_hidden_before_are_found_again_at_the_next_start() {
    let account = Account::new().await;
    write(&account.own(), SESSION, &account.lines(1..=3));
    account.fixture.runtime.ensure_ready().await.unwrap();
    account.until_back().await;
    let said = account.lines(1..=3);
    assert_eq!(account.read(SESSION).as_deref(), Some(said.as_str()));
    let earlier = account.lines(1..=2);
    assert_eq!(account.read(EARLIER).as_deref(), Some(earlier.as_str()));
}

#[tokio::test]
async fn a_folder_that_never_comes_back_leaves_its_conversations_with_the_account() {
    let account = Account::new().await;
    account.unplug();
    account.fixture.runtime.ensure_ready().await.unwrap();
    account.say(SESSION, &account.lines(1..=3));
    tokio::time::sleep(Duration::from_secs(12)).await;
    account.say(SESSION, &account.lines(4..=4));
    let said = account.lines(1..=4);
    assert_eq!(account.read(SESSION).as_deref(), Some(said.as_str()));
    assert!(account.is_settled());
    let in_library = account.library().join(format!("{SESSION}.jsonl"));
    assert!(!in_library.exists(), "it stays with the account");
}

/// The file server keeps to what it has, so that Linux finds them only where they are.
#[tokio::test]
async fn conversations_stay_where_they_are_while_the_folder_is_refused() {
    let account = Account::new().await;
    account.unplug();
    account.fixture.runtime.ensure_ready().await.unwrap();
    account.say(SESSION, &account.lines(1..=3));
    let vm = account.fixture.hypervisor.last_vm();
    vm.refuses_shares.store(true, Ordering::SeqCst);
    account.plug_in();
    let runtime = &account.fixture.runtime;
    account
        .until("the folder is refused", |_| {
            runtime.conversation_move() == Some(ConversationMove::Unfinished)
        })
        .await;
    let said = account.lines(1..=3);
    assert_eq!(account.read(SESSION).as_deref(), Some(said.as_str()));
    assert!(account.own().exists());

    vm.refuses_shares.store(false, Ordering::SeqCst);
    let sharing = SessionSharing::Conversations(runtime.id());
    runtime.set_session_sharing(sharing).await.unwrap();
    account.until_back().await;
    assert_eq!(account.read(SESSION).as_deref(), Some(said.as_str()));
    assert!(!account.own().exists());
}

/// The folder went away while a conversation in it went on: its record is cut in two.
#[tokio::test]
async fn a_conversation_cut_in_two_is_whole_again() {
    let account = Account::new().await;
    account.fixture.runtime.ensure_ready().await.unwrap();
    account.until_back().await;
    account.say(SESSION, &account.lines(1..=2));
    account.unplug();
    // Any change of the shared folders leaves it out now.
    let runtime = &account.fixture.runtime;
    let sharing = SessionSharing::Conversations(runtime.id());
    runtime.set_session_sharing(sharing).await.unwrap();
    assert!(!account.is_folder_shared());
    account.say(SESSION, &account.lines(3..=4));

    account.plug_in();
    account.until_back().await;
    let said = account.lines(1..=4);
    assert_eq!(account.read(SESSION).as_deref(), Some(said.as_str()));
}

/// One conversation went on differently on either side: neither says all of it.
#[tokio::test]
async fn of_two_versions_of_a_conversation_both_are_kept() {
    let account = Account::new().await;
    let cwd = account.folder.to_str().unwrap();
    let here = account.lines([1, 2]) + &line_after(cwd, 7, 2);
    let own = account.lines([1, 2]) + &line_after(cwd, 8, 2);
    write(&account.library(), SESSION, &here);
    write(&account.own(), SESSION, &own);
    account.fixture.runtime.ensure_ready().await.unwrap();
    account.until_back().await;
    assert_eq!(account.read(SESSION).as_deref(), Some(here.as_str()));
    let kept = fs::read_to_string(account.backup().join(format!("{SESSION}.jsonl")));
    assert_eq!(kept.unwrap(), own);
}

/// Claude Code goes on writing while the folder comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_said_while_the_folder_comes_back_is_lost() {
    let account = Account::new().await;
    account.unplug();
    account.fixture.runtime.ensure_ready().await.unwrap();
    account.say(SESSION, &account.lines(1..=1));
    let registered = format!(r#"{{"pid":10,"sessionId":"{SESSION}","status":"busy"}}"#);
    let os = Arc::clone(&account.fixture.hypervisor.os);
    os.lock().unwrap().open_conversations = vec![registered];

    let is_over = Arc::new(AtomicBool::new(false));
    let writer = {
        let (is_over, name) = (Arc::clone(&is_over), account.name());
        let vm = account.fixture.hypervisor.last_vm();
        let cwd = account.folder.to_str().unwrap().to_owned();
        std::thread::spawn(move || {
            // Linux remembers for a second where a name led.
            let (mut looked, mut project) = (Instant::now(), seen(&vm, &name));
            let mut number = 1;
            while !is_over.load(Ordering::SeqCst) {
                if looked.elapsed() > Duration::from_secs(1) {
                    (looked, project) = (Instant::now(), seen(&vm, &name));
                }
                number += 1;
                append(&project, SESSION, &line(&cwd, number));
                std::thread::sleep(Duration::from_millis(3));
            }
            number
        })
    };
    account.plug_in();
    account.until_back().await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    is_over.store(true, Ordering::SeqCst);
    let last = writer.join().unwrap();

    let read = account.read(SESSION).unwrap();
    for number in 1..=last {
        let said = account.lines([number]);
        assert!(read.contains(&said), "line {number} of {last} is missing");
    }
    assert!(
        read.ends_with(&account.lines([last])),
        "the last comes last"
    );
}
