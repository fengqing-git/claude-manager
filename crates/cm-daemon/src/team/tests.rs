//! Tasks end to end through the tools, with an in-memory database, a scratch repository
//! and a scripted helper Linux whose `claude` runs the test plays. Paths are Mac paths.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_model::{
    Environment, Folder, FolderId, FolderIdentity, InstanceId, InstanceName, Language, Locale,
    Resources, Timezone,
};
use cm_proto::TeamJobState;
use cm_store::{NewInstanceRecord, Store, TeamSettingsRecord};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::Team;
use super::delegate::Caller;
use super::testing::{COMMIT, FakeClaude, FakeLinux};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

#[path = "tests_capacity.rs"]
mod capacity;
#[path = "tests_clean.rs"]
mod clean;
#[path = "tests_cleanup.rs"]
mod cleanup;
#[path = "tests_control.rs"]
mod control;
#[path = "tests_health.rs"]
mod health;
#[path = "tests_limits.rs"]
mod limits;
#[path = "tests_orders.rs"]
mod orders;
#[path = "tests_pause.rs"]
mod pause;
#[path = "tests_quota.rs"]
mod quota;
#[path = "tests_recovery.rs"]
mod recovery;
#[path = "tests_remove.rs"]
mod remove;
#[path = "tests_safety.rs"]
mod safety;
#[path = "tests_start.rs"]
mod start;
#[path = "tests_time.rs"]
mod time;
#[path = "tests_usage.rs"]
mod usage;

pub(super) const SESSION: &str = "5f0c7d2e-1111-4a5b-9c3d-000000000001";

pub(super) struct Fixture {
    _dir: tempfile::TempDir,
    pub(super) root: PathBuf,
    pub(super) repo: PathBuf,
    pub(super) instances: PathBuf,
    pub(super) team: Arc<Team>,
    pub(super) linux: Arc<FakeLinux>,
    pub(super) claudes: mpsc::UnboundedReceiver<FakeClaude>,
    pub(super) store: StoreHandle,
    pub(super) events: EventBus,
    pub(super) main: InstanceId,
    pub(super) helper: InstanceId,
    pub(super) other: InstanceId,
    pub(super) folder: FolderId,
    /// The language the app shows tasks in.
    pub(super) language: Arc<std::sync::Mutex<Language>>,
}

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

fn share(store: &mut Store, path: &std::path::Path, accounts: &[InstanceId]) -> FolderId {
    let folder = Folder {
        id: FolderId::generate(),
        path: path.to_str().unwrap().to_owned(),
        identity: FolderIdentity {
            file_id: 1,
            birth_ns: 1,
        },
        created_at: Timestamp::UNIX_EPOCH,
    };
    store.create_folder(&folder, accounts, &[]).unwrap();
    folder.id
}

pub(super) async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::create_dir_all(root.join("plain")).unwrap();
    std::fs::create_dir_all(root.join("elsewhere")).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let helper = account(&mut store, "Lucky");
    let other = account(&mut store, "Other");
    let folder = share(&mut store, &repo, &[main, helper]);
    share(&mut store, &root.join("plain"), &[main, helper]);
    store
        .set_team_settings(&TeamSettingsRecord {
            instance: main,
            enabled: true,
            helpers: vec![helper, other],
            agents: Vec::new(),
            factory_running: true,
        })
        .unwrap();
    let store = StoreHandle::new(store);
    let events = EventBus::new();
    let (linux, claudes) = FakeLinux::new();
    let instances = root.join("instances");
    let language = Arc::new(std::sync::Mutex::new(Language::En));
    let team = Team::new(
        store.clone(),
        events.clone(),
        instances.clone(),
        Arc::clone(&linux) as Arc<dyn super::Linux>,
        super::testing::computer(&root),
        {
            let language = Arc::clone(&language);
            Box::new(move || *language.lock().unwrap())
        },
    );
    Fixture {
        _dir: dir,
        root,
        repo,
        instances,
        team,
        linux,
        claudes,
        store,
        events,
        main,
        helper,
        other,
        folder,
        language,
    }
}

impl Fixture {
    /// Lists Lucky alone to take Main's tasks. Other does not see the repository, but a task
    /// gives it the folder as it starts (`share`), so a test that needs Lucky alone takes Other
    /// off the list.
    pub(super) async fn only_lucky(&self) {
        let (main, helper) = (self.main, self.helper);
        self.store
            .call(move |store| {
                store.set_team_settings(&TeamSettingsRecord {
                    instance: main,
                    enabled: true,
                    helpers: vec![helper],
                    agents: Vec::new(),
                    factory_running: true,
                })
            })
            .await
            .unwrap();
    }

    pub(super) fn caller(&self) -> Caller {
        Caller::new(self.main, self.repo.join("src"), None)
    }

    /// A tool's JSON answer, and whether it is an error.
    pub(super) async fn call(&self, tool: &str, arguments: Value) -> (Value, bool) {
        self.call_as(&self.caller(), tool, arguments).await
    }

    pub(super) async fn call_as(
        &self,
        caller: &Caller,
        tool: &str,
        arguments: Value,
    ) -> (Value, bool) {
        let answer = super::tools::call(&self.team, caller, tool, arguments).await;
        let text = answer["content"][0]["text"].as_str().unwrap();
        (
            serde_json::from_str(text).unwrap(),
            answer["isError"].as_bool().unwrap(),
        )
    }

    /// Hands Lucky a task and returns its id and the `claude` run, which has read the task
    /// and said its session started.
    pub(super) async fn started(&mut self, extra: Value) -> (String, FakeClaude) {
        let mut arguments =
            json!({"account": "Lucky", "task": "Fix the login test", "title": "Fix login"});
        if let Value::Object(extra) = extra {
            arguments.as_object_mut().unwrap().extend(extra);
        }
        let (answer, is_error) = self.call("delegate", arguments).await;
        assert!(!is_error, "{answer}");
        let job = answer["job"].as_str().unwrap().to_owned();
        let mut claude = self.claudes.recv().await.unwrap();
        assert_eq!(claude.read_input().await, "Fix the login test");
        claude
            .say(json!({"type": "system", "subtype": "init", "session_id": SESSION, "model": "claude-opus-4-1"}))
            .await;
        self.until(&job, |job| job.model.as_deref() == Some("claude-opus-4-1"))
            .await;
        (job, claude)
    }

    /// Waits a moment for the task to get there.
    pub(super) async fn until(&self, id: &str, reached: impl Fn(&cm_proto::TeamJob) -> bool) {
        for _ in 0..500 {
            if self.team.job(id).is_some_and(|job| reached(&job)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the task did not get there: {:?}", self.team.job(id));
    }

    pub(super) async fn waited(&self, id: &str) -> Value {
        let (answer, is_error) = self
            .call("wait", json!({"jobs": [id], "wait_ms": 20000}))
            .await;
        assert!(!is_error, "{answer}");
        answer["jobs"][0].clone()
    }
}

pub(super) fn tool_use(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
}

pub(super) fn tool_result(id: &str) -> Value {
    json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]}})
}

pub(super) fn result(text: &str, is_error: bool) -> Value {
    json!({"type": "result", "subtype": "success", "is_error": is_error, "result": text, "session_id": SESSION})
}

#[tokio::test]
async fn a_task_works_in_its_own_worktree_and_reports_back() {
    let mut fixture = fixture().await;
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "claude2", "task": "Fix the login test", "title": "Fix login",
                "model": "opus", "effort": "high"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    assert!(super::naming::is_job_id(&job), "{job}");
    let worktree = fixture
        .repo
        .join(format!(".claude/worktrees/cm-lucky-{job}"));
    assert_eq!(answer["helper"], "Lucky");
    assert_eq!(answer["branch"], format!("cm/lucky/{job}"));
    assert_eq!(answer["worktree"], worktree.to_str().unwrap());
    assert_eq!(answer["base"], COMMIT);
    let note = answer["note"].as_str().unwrap();
    assert!(note.contains("starts from 0123456789ab "), "{note}");
    assert!(note.contains("not committed"), "{note}");
    assert!(note.contains(worktree.to_str().unwrap()), "{note}");
    assert!(
        note.contains(&format!("`git merge cm/lucky/{job}`")),
        "{note}"
    );

    let mut claude = fixture.claudes.recv().await.unwrap();
    assert_eq!(claude.account, fixture.helper);
    assert_eq!(claude.cwd, worktree);
    for (option, value) in [
        ("--output-format", "stream-json"),
        ("--permission-mode", "bypassPermissions"),
        ("--model", "opus"),
        ("--effort", "high"),
    ] {
        assert_eq!(claude.option(option), Some(value), "{option}");
    }
    assert!(claude.args.contains(&"-p".to_owned()));
    assert!(claude.args.contains(&"--verbose".to_owned()));
    assert_eq!(claude.option("--resume"), None);
    let instructions = claude.option("--append-system-prompt").unwrap();
    assert!(instructions.contains(worktree.to_str().unwrap()));
    assert!(instructions.contains("\"Main\""));
    let branch = format!("cm/lucky/{job}");
    let git = fixture.linux.git();
    let resolve = |base: &str| {
        ["rev-parse", "--verify", "--quiet", "--end-of-options"]
            .into_iter()
            .map(str::to_owned)
            .chain([format!("{base}^{{commit}}")])
            .collect::<Vec<_>>()
    };
    // The start is resolved at once in the main account's own Linux, then checked again
    // in the helper's.
    let ran_by: Vec<_> = fixture
        .linux
        .programs
        .lock()
        .unwrap()
        .iter()
        .map(|(account, _, _)| *account)
        .collect();
    assert_eq!(ran_by[0], fixture.main);
    assert!(ran_by[1..].iter().all(|account| *account == fixture.helper));
    assert_eq!(git[0], resolve("HEAD"));
    assert_eq!(git[1], resolve(COMMIT));
    assert_eq!(git[2], ["check-ignore", "-q", ".claude/worktrees/probe"]);
    assert_eq!(git[3], ["rev-parse", "--git-path", "info/exclude"]);
    assert_eq!(
        git[4][2..],
        ["sh", ".git/info/exclude", "/.claude/worktrees/"]
    );
    assert_eq!(git[6][0], "-c", "a script run by sh");
    assert_eq!(
        git[6][3..],
        [worktree.to_str().unwrap(), fixture.repo.to_str().unwrap()],
        "the new worktree's git link is made relative"
    );
    assert_eq!(git[7], ["config", "--get", "user.email"]);
    // Git in the helper's Linux knows nobody, so commits name the account.
    assert_eq!(
        claude.env,
        super::naming::git_identity("Lucky", "lucky"),
        "no git setting changes"
    );
    assert!(instructions.contains("never through the `host` tools"));
    assert_eq!(
        fixture.team.job(&job).unwrap().note.as_deref(),
        Some("Starts from 0123456789ab; changes not committed are not included.")
    );
    assert_eq!(
        git[5],
        [
            "worktree",
            "add",
            "--quiet",
            "-b",
            &branch,
            worktree.to_str().unwrap(),
            COMMIT
        ]
    );
    assert_eq!(claude.read_input().await, "Fix the login test");
    assert_eq!(fixture.team.job(&job).unwrap().state, TeamJobState::Working);

    claude
        .say(json!({"type": "system", "subtype": "init", "session_id": SESSION, "model": "claude-opus-4-1"}))
        .await;
    claude
        .say(tool_use(
            "a",
            "Edit",
            json!({"file_path": worktree.join("src/login.ts").to_str().unwrap()}),
        ))
        .await;
    claude.say(tool_result("a")).await;
    claude
        .say(result("## What I did\nFixed the login test.", false))
        .await;
    claude.exit(0).await;

    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "review", "{snapshot}");
    assert_eq!(snapshot["helper"], "Lucky");
    assert_eq!(snapshot["model"], "claude-opus-4-1");
    assert_eq!(snapshot["report"], "## What I did\nFixed the login test.");
    assert!(
        snapshot["diffStat"]
            .as_str()
            .unwrap()
            .contains("1 file changed")
    );
    assert_eq!(snapshot["commits"], json!(["abc1234 Fix the test"]));
    assert_eq!(snapshot["uncommitted"], json!(["?? notes.txt"]));
    let done = fixture.team.job(&job).unwrap();
    assert_eq!(done.changed_files, Some(1));
    assert_eq!(
        done.summary.as_deref(),
        Some("## What I did\nFixed the login test.")
    );
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert_eq!(stored[0].state, "review");
    assert_eq!(stored[0].session_id.as_deref(), Some(SESSION));
    assert_eq!(stored[0].base, COMMIT);
    let report = super::report::folder(&fixture.instances, fixture.main).join(format!("{job}.md"));
    assert!(report.is_file());
}

#[tokio::test]
async fn refuses_what_the_main_account_may_not_ask() {
    let fixture = fixture().await;
    let delegate = |account: &str| json!({"account": account, "task": "Do it", "title": "Do it"});
    let refusal = |answer: Value| answer["error"].as_str().unwrap().to_owned();

    let (answer, is_error) = fixture.call("delegate", delegate("Nobody")).await;
    assert!(is_error);
    assert!(refusal(answer).contains("not one of the accounts"));

    // Accounts that do not see the folder, or only read it, get it as their task starts;
    // a folder that cannot be given to them is refused before anything starts.
    *fixture.linux.share_error.lock().unwrap() =
        Some("another folder now sits at /repo; share it again in Claude Manager".into());
    let (answer, _) = fixture.call("delegate", delegate("Other")).await;
    let refused = refusal(answer);
    assert!(refused.contains("Other cannot work in"), "{refused}");
    assert!(refused.contains("another folder now sits at"), "{refused}");
    let (folder, helper) = (fixture.folder, fixture.helper);
    fixture
        .store
        .call(move |store| store.set_folder_read_only(folder, helper, true))
        .await
        .unwrap();
    let (answer, _) = fixture.call("delegate", delegate("Lucky")).await;
    assert!(refusal(answer).contains("Lucky cannot work in"));
    assert!(fixture.linux.shares.lock().unwrap().is_empty());
    *fixture.linux.share_error.lock().unwrap() = None;

    let plain = Caller::new(fixture.main, fixture.root.join("plain"), None);
    let (answer, _) = fixture.call_as(&plain, "delegate", delegate("Lucky")).await;
    assert!(refusal(answer).contains("not in a git repository"));

    let elsewhere = Caller::new(fixture.main, fixture.root.join("elsewhere"), None);
    let (answer, _) = fixture
        .call_as(&elsewhere, "delegate", delegate("Lucky"))
        .await;
    assert!(refusal(answer).contains("not in a folder shared with this account"));

    for (arguments, expected) in [
        (
            json!({"account": "Lucky", "task": "x".repeat(32 * 1024 + 1), "title": "t"}),
            "32 KiB",
        ),
        (
            json!({"account": "Lucky", "task": "x", "title": "a\nb"}),
            "one line",
        ),
        (
            json!({"account": "Lucky", "task": "x", "title": "t", "base": "--exec=x"}),
            "base",
        ),
        (
            json!({"account": "Lucky", "task": "x", "title": "t", "model": "a b"}),
            "model",
        ),
        (
            json!({"account": "Lucky", "task": "x", "title": "t", "surprise": 1}),
            "not valid",
        ),
    ] {
        let (answer, is_error) = fixture.call("delegate", arguments).await;
        assert!(is_error);
        assert!(refusal(answer.clone()).contains(expected), "{answer}");
    }

    let main = fixture.main;
    fixture
        .store
        .call(move |store| {
            store.set_team_settings(&TeamSettingsRecord {
                instance: main,
                enabled: false,
                helpers: Vec::new(),
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
    let (answer, _) = fixture.call("helpers", json!({})).await;
    assert!(refusal(answer).contains("turned off"));
    assert!(fixture.team.admits(fixture.main).await.is_err());
    assert!(
        fixture.linux.programs.lock().unwrap().is_empty(),
        "nothing ran"
    );
}

#[tokio::test]
async fn delegations_are_limited_to_ten_a_minute() {
    let fixture = fixture().await;
    for _ in 0..10 {
        let (answer, _) = fixture
            .call(
                "delegate",
                json!({"account": "Nobody", "task": "x", "title": "t"}),
            )
            .await;
        assert!(answer["error"].as_str().unwrap().contains("not one of"));
    }
    let (answer, _) = fixture
        .call(
            "delegate",
            json!({"account": "Nobody", "task": "x", "title": "t"}),
        )
        .await;
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("in the last minute")
    );
}

#[tokio::test]
async fn a_task_for_an_account_without_the_folder_shares_it_as_it_starts() {
    let mut fixture = fixture().await;
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Other", "task": "Fix the login test", "title": "Fix login"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    let mut claude = fixture.claudes.recv().await.unwrap();
    assert_eq!(claude.account, fixture.other);
    assert_eq!(claude.read_input().await, "Fix the login test");
    assert_eq!(
        *fixture.linux.shares.lock().unwrap(),
        [super::linux::FolderShare {
            folder: fixture.folder,
            account: fixture.other,
            task: cm_store::TaskShare {
                leader: fixture.main,
                job: job.clone(),
                // Named by its title: people never see a task's number.
                label: "Fix login".into(),
            },
        }],
        "the repository's folder, nothing around it, before Other starts"
    );

    // Lucky may change it already: nothing to share.
    let (_job, _claude) = fixture.started(json!({})).await;
    assert_eq!(fixture.linux.shares.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn helpers_lists_who_can_take_work_here() {
    let mut fixture = fixture().await;
    let (_job, _claude) = fixture.started(json!({})).await;
    let (answer, is_error) = fixture.call("helpers", json!({})).await;
    assert!(!is_error, "{answer}");
    let unread = json!({"state": "available",
        "fiveHour": {"usedPercent": null, "unread": super::listing::UNREAD},
        "weekly": {"usedPercent": null, "unread": super::listing::UNREAD}});
    assert_eq!(
        answer["helpers"],
        json!([
            {"type": "account", "account": "Lucky", "command": "claude2", "state": "running",
                "folderShared": true, "writable": true, "activeJobs": 1,
                "concurrency": "follows the main account's limit", "usage": unread},
            {"type": "account", "account": "Other", "command": "claude3", "state": "running",
                "folderShared": false, "writable": false, "sharedWhenTaskStarts": true,
                "activeJobs": 0, "usage": unread,
                "concurrency": "follows the main account's limit"},
        ])
    );
    // With a number set, its own sub-sessions count against it too.
    limits::set_task_limit(&fixture, fixture.helper, Some(3)).await;
    let _sub_session = fixture.team.open_sub_session(fixture.helper);
    let (answer, _) = fixture.call("helpers", json!({})).await;
    assert_eq!(answer["helpers"][0]["activeJobs"], 2);
    assert_eq!(answer["helpers"][0]["concurrency"], 3);
}

#[tokio::test]
async fn a_helper_at_work_cannot_hand_tasks_on() {
    let mut fixture = fixture().await;
    let (helper, other) = (fixture.helper, fixture.other);
    fixture
        .store
        .call(move |store| {
            store.set_team_settings(&TeamSettingsRecord {
                instance: helper,
                enabled: true,
                helpers: vec![other],
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
    assert!(fixture.team.admits(fixture.helper).await.is_ok());
    let (_job, claude) = fixture.started(json!({})).await;
    let refused = fixture.team.admits(fixture.helper).await.unwrap_err();
    assert!(refused.contains("working on a task for another account"));
    let caller = Caller::new(fixture.helper, fixture.repo.clone(), None);
    let (answer, is_error) = fixture
        .call_as(
            &caller,
            "delegate",
            json!({"account": "Other", "task": "x", "title": "t"}),
        )
        .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("cannot hand tasks on")
    );
    drop(claude);
}

#[tokio::test]
async fn tasks_of_other_main_accounts_are_out_of_reach() {
    let mut fixture = fixture().await;
    let (job, _claude) = fixture.started(json!({})).await;
    let (other, helper) = (fixture.other, fixture.helper);
    fixture
        .store
        .call(move |store| {
            store.set_team_settings(&TeamSettingsRecord {
                instance: other,
                enabled: true,
                helpers: vec![helper],
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
    let stranger = Caller::new(fixture.other, fixture.repo.clone(), None);
    for tool in ["pause", "cancel"] {
        let (answer, is_error) = fixture.call_as(&stranger, tool, json!({"job": job})).await;
        assert!(is_error);
        assert!(answer["error"].as_str().unwrap().contains("no task"));
    }
    let (answer, _) = fixture
        .call_as(&stranger, "wait", json!({"jobs": [job], "wait_ms": 0}))
        .await;
    assert!(answer["error"].as_str().unwrap().contains("no task"));
    assert_eq!(fixture.team.job(&job).unwrap().state, TeamJobState::Working);
}

#[tokio::test]
async fn steps_reach_clients_at_most_once_a_second() {
    let mut fixture = fixture().await;
    let mut events = fixture.events.subscribe();
    let (job, claude) = fixture.started(json!({})).await;
    while events.try_recv().is_ok() {}
    for n in 0..5 {
        claude
            .say(tool_use(
                &format!("b{n}"),
                "Read",
                json!({"file_path": format!("f{n}.rs")}),
            ))
            .await;
    }
    fixture
        .until(&job, |job| job.step.as_deref() == Some("Read f4.rs"))
        .await;
    tokio::time::sleep(Duration::from_millis(2000)).await;
    let mut steps = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let cm_proto::Event::TeamJob(job) = event {
            steps.push(job.step.clone());
        }
    }
    assert!(steps.len() <= 2, "{steps:?}");
    assert_eq!(steps.last().unwrap().as_deref(), Some("Read f4.rs"));
}
