//! A daemon whose conversations run on scripted runners, with the accounts Work and Personal
//! (both sharing the project folder) and a team whose 監工 role has them in that order.

use std::time::Duration;

use cm_client::{Client, EventStream};
use cm_daemon::testing::{ScriptedConversation, ScriptedRunners, script_chats, time_leads};
use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_model::InstanceId;
use cm_proto::chat::ChatRef;
use cm_proto::{
    Event, NewInstance, NewTeam, ResourcesPatch, SetTeamMembers, StartTeamGoal, Team, TeamGoal,
    TeamGoalState, TeamMemberRef, TeamMemberSetting, TeamTarget, method,
};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::common::{
    TestDaemon, WAIT, canonical, create_proxy, fast_timing, next_event, project_dir, share,
};

/// How long a goal may go without a turn here before it is idle, and how often it is looked at.
pub const IDLE: Duration = Duration::from_millis(1500);
pub const TICK: Duration = Duration::from_millis(100);

pub struct Leads {
    pub daemon: TestDaemon,
    pub cli: Client,
    pub events: EventStream,
    /// The connection `events` come on.
    _listener: Client,
    pub work: InstanceId,
    pub personal: InstanceId,
    pub project: TempDir,
    pub team: Team,
    pub runners: ScriptedRunners,
}

/// Which accounts sync their conversations, and the lead role's members with their
/// concurrency.
pub struct Setup {
    pub is_personal_synced: bool,
    /// Whether the project folder is shared with Personal from the start.
    pub is_personal_shared: bool,
    pub leads: Vec<(&'static str, u32)>,
    /// A lead's own model and effort in the role, by name; the others follow the role.
    pub choices: Vec<(&'static str, &'static str, &'static str)>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            is_personal_synced: true,
            is_personal_shared: true,
            leads: vec![("Work", 2), ("Personal", 2)],
            choices: Vec::new(),
        }
    }
}

/// A daemon whose home folder, and so whose Claude Code library, is in `dir`.
async fn launch(dir: TempDir) -> TestDaemon {
    let shortcuts = crate::common::test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

pub async fn account(client: &Client, name: &str, is_synced: bool) -> InstanceId {
    let proxy = create_proxy(client, &format!("{name} proxy")).await;
    client
        .call::<method::InstanceCreate>(NewInstance {
            name: name.into(),
            proxy_id: Some(proxy),
            color: None,
            timezone: Some("Asia/Taipei".into()),
            locale: None,
            resources: ResourcesPatch::default(),
            share_sessions: true,
            sync_host_sessions: is_synced,
            claude_version: None,
        })
        .await
        .unwrap()
        .instance
        .id
}

impl Leads {
    pub async fn start(setup: Setup) -> Self {
        let dir = TempDir::new().unwrap();
        let daemon = launch(dir).await;
        let cli = daemon.client().await;
        let events_client = daemon.client().await;
        let events = events_client.subscribe(None).await.unwrap();
        let work = account(&cli, "Work", true).await;
        let personal = account(&cli, "Personal", setup.is_personal_synced).await;
        let project = project_dir();
        share(&cli, project.path(), work).await;
        if setup.is_personal_shared {
            share(&cli, project.path(), personal).await;
        }
        let runners =
            script_chats(daemon.paths.data_dir(), Duration::from_millis(400), TICK).unwrap();
        time_leads(daemon.paths.data_dir(), IDLE, TICK).unwrap();
        let folder = canonical(project.path()).to_str().unwrap().to_owned();
        let team = cli
            .call::<method::TeamsCreate>(NewTeam {
                name: "App".into(),
                folders: vec![folder],
                with_presets: true,
            })
            .await
            .unwrap();
        let members = setup
            .leads
            .iter()
            .map(|(name, concurrency)| {
                let chosen = setup.choices.iter().find(|(lead, _, _)| lead == name);
                TeamMemberSetting {
                    worker: TeamMemberRef::Account(if *name == "Work" { work } else { personal }),
                    concurrency: *concurrency,
                    model: chosen.map(|(_, model, _)| (*model).to_owned()),
                    effort: chosen.map(|(_, _, effort)| (*effort).to_owned()),
                }
            })
            .collect();
        let team = cli
            .call::<method::TeamsSetMembers>(SetTeamMembers {
                team: team.id.clone(),
                role: "lead".into(),
                members,
            })
            .await
            .unwrap();
        Self {
            daemon,
            cli,
            events,
            _listener: events_client,
            work,
            personal,
            project,
            team,
            runners,
        }
    }

    pub fn chat_instance(id: InstanceId) -> cm_proto::chat::InstanceId {
        id.to_string().parse().unwrap()
    }

    pub async fn start_goal(&self, text: &str) -> TeamGoal {
        self.cli
            .call::<method::TeamsStartGoal>(StartTeamGoal {
                team: self.team.id.clone(),
                text: text.into(),
                folder: None,
            })
            .await
            .unwrap()
    }

    pub async fn goals(&self) -> Vec<TeamGoal> {
        self.cli
            .call::<method::TeamsGoals>(TeamTarget {
                team: self.team.id.clone(),
            })
            .await
            .unwrap()
    }

    pub async fn goal(&self, id: &str) -> TeamGoal {
        self.goals()
            .await
            .into_iter()
            .find(|goal| goal.id == id)
            .unwrap()
    }

    /// The next `teams.goal` of goal `id` that meets `wanted`.
    pub async fn goal_event(&mut self, id: &str, wanted: impl Fn(&TeamGoal) -> bool) -> TeamGoal {
        let event = next_event(
            &mut self.events,
            |event| matches!(event, Event::TeamsGoal(goal) if goal.id == id && wanted(goal)),
        )
        .await;
        match event {
            Event::TeamsGoal(goal) => *goal,
            _ => unreachable!(),
        }
    }

    /// The scripted conversation that runs `chat`, once it was started.
    pub async fn conversation(&self, chat: &ChatRef) -> ScriptedConversation {
        tokio::time::timeout(WAIT, async {
            loop {
                if let Some(found) = self.runners.find(chat) {
                    return found;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the conversation starts")
    }

    /// Claude Code's record of `session` in the shared library, as a synced lead leaves it:
    /// another synced lead can take the conversation up from it.
    pub fn record(&self, session: &str) {
        let folder = canonical(self.project.path()).to_str().unwrap().to_owned();
        crate::hidden::transcript(self, session, &folder, "Fix the login page");
    }

    /// Waits until goal `id` stands as `wanted` says, by asking.
    pub async fn until(
        &self,
        id: &str,
        what: &str,
        wanted: impl Fn(&TeamGoal) -> bool,
    ) -> TeamGoal {
        tokio::time::timeout(WAIT, async {
            loop {
                let goal = self.goal(id).await;
                if wanted(&goal) {
                    return goal;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the goal comes to be {what}"))
    }

    pub async fn stop(self) {
        drop(self.cli);
        self.daemon.stop().await;
    }

    /// The daemon stops and starts again on the same data, as an app update has it.
    pub async fn restarted(self) -> Restarted {
        drop(self.cli);
        drop(self.events);
        let dir = self.daemon.stop().await;
        let daemon = launch(dir).await;
        let cli = daemon.client().await;
        Restarted {
            daemon,
            cli,
            _project: self.project,
            team: self.team,
        }
    }

    /// `teams.openGoal`.
    pub async fn open_goal(&self, id: &str) -> TeamGoal {
        self.cli
            .call::<method::TeamsOpenGoal>(cm_proto::TeamGoalTarget { goal: id.into() })
            .await
            .unwrap()
    }
}

/// See [`Leads::restarted`].
pub struct Restarted {
    pub daemon: TestDaemon,
    pub cli: Client,
    _project: TempDir,
    pub team: Team,
}

impl Restarted {
    pub async fn goal(&self, id: &str) -> TeamGoal {
        self.cli
            .call::<method::TeamsGoals>(TeamTarget {
                team: self.team.id.clone(),
            })
            .await
            .unwrap()
            .into_iter()
            .find(|goal| goal.id == id)
            .unwrap()
    }
}

pub fn is_running(goal: &TeamGoal) -> bool {
    goal.state == TeamGoalState::Running
}

fn enters(conversation: &ScriptedConversation) -> usize {
    conversation
        .typed()
        .iter()
        .filter(|typed| typed.as_str() == "Type(\"\\r\")")
        .count()
}

/// Waits until the engine puts a message containing `text` into the box, has the plugin say
/// it filled it, and waits for the Enter: the message went in. Its whole text.
pub async fn entered(conversation: &ScriptedConversation, text: &str) -> String {
    let before = enters(conversation);
    let fill = tokio::time::timeout(WAIT, async {
        loop {
            let found = conversation.sent("fill_prompt").into_iter().find(|fill| {
                fill["text"]
                    .as_str()
                    .is_some_and(|filled| filled.contains(text))
            });
            if let Some(fill) = found {
                return fill;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "{text:?} went into the box; sent {:?}",
            conversation.sent("fill_prompt")
        )
    });
    conversation.line(event(json!({
        "kind": "prompt_filled", "requestId": fill["requestId"], "isFilled": true, "refusal": null,
    })));
    tokio::time::timeout(WAIT, async {
        while enters(conversation) == before {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Enter follows");
    fill["text"].as_str().unwrap_or_default().to_owned()
}

/// The messages that went into the box so far.
pub fn filled(conversation: &ScriptedConversation) -> Vec<String> {
    conversation
        .sent("fill_prompt")
        .iter()
        .filter_map(|fill| fill["text"].as_str().map(str::to_owned))
        .collect()
}

/// The bridge is ready and the plugin says `hello`, for a new conversation: the `/model` the
/// engine opens to read the models ends at once, as it would once read.
pub fn hello() -> Vec<Value> {
    let mut lines: Vec<Value> = cm_daemon::testing::ready_and_hello().into();
    lines.push(event(
        json!({ "kind": "command_output", "name": "model", "args": "", "text": "Kept model" }),
    ));
    lines
}

pub fn event(raw: Value) -> Value {
    json!({ "type": "event", "event": raw })
}

/// A turn of the person's `asked` that Claude answers with `words`.
pub fn answered(turn: &str, asked: &str, words: &str) -> Vec<Value> {
    vec![
        event(json!({ "kind": "user", "text": asked, "origin": "composer", "images": 0 })),
        event(json!({ "kind": "turn_start", "turn": turn })),
        event(json!({ "kind": "text", "turn": turn, "block": format!("{turn}-b"), "text": words })),
        event(json!({ "kind": "turn_end", "turn": turn, "reason": "answer", "detail": "" })),
    ]
}

/// A turn of the person's `asked` that Claude Code ends on `detail`, such as a usage limit.
pub fn failed(turn: &str, asked: &str, detail: &str) -> Vec<Value> {
    vec![
        event(json!({ "kind": "user", "text": asked, "origin": "composer", "images": 0 })),
        event(json!({ "kind": "turn_start", "turn": turn })),
        event(json!({ "kind": "turn_end", "turn": turn, "reason": "error", "detail": detail })),
    ]
}

pub const LIMIT: &str = "You've hit your limit · resets 3pm (Asia/Taipei)";
