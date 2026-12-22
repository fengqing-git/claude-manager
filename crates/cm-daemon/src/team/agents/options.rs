//! The models an agent on this computer offers, asked of the agent itself
//! (`team.agentOptions`): Codex through `codex app-server` (`initialize`, `initialized`,
//! `model/list`), Claude Code through its stream-json `initialize` request, which uses no
//! model, Antigravity CLI through `agy models` and the efforts its `--help` lists, a catalog CLI
//! through the command its entry names. Each answer is kept for five minutes per kind (or
//! catalog CLI) and program (and Codex home). Codex lists models its sign-in may not take:
//! those known to need an API key are left out under a ChatGPT sign-in.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::time::Duration;

use cm_model::Language;
use cm_proto::{AgentModel, AgentOptions, AgentOptionsQuery, ApiError, HostAgentKind};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::catalog::Cli;
use super::command::Choice;
use super::process::Launch;
use super::{Agent, Problem, kind_name, program};
use crate::team::Team;
use crate::team::converse::{Failure, Heard, converse};
use crate::team::models;

/// How long an agent may take to answer.
pub(in crate::team) const ASK_LIMIT: Duration = Duration::from_secs(15);
const FRESH_FOR: Duration = Duration::from_secs(300);
/// Pages of `model/list` followed.
const MAX_PAGES: u64 = 5;
/// Models Codex lists but refuses under a ChatGPT sign-in, as it said with `model_not_found`:
/// "not supported when using Codex with a ChatGPT account".
const CHATGPT_REFUSES: &[&str] = &["gpt-5.5"];

/// How Codex is signed in, as `codex login status` says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::team) enum SignIn {
    #[default]
    Unknown,
    ChatGpt,
    ApiKey,
}

/// What an agent program offered and when it said so, and its sign-in then.
#[derive(Debug, Default)]
pub(in crate::team) struct Offered {
    read: Option<(Instant, Vec<AgentModel>)>,
    sign_in: SignIn,
}

impl Offered {
    /// The model it marked as its default when it last said.
    pub(in crate::team) fn default_model(&self) -> Option<&str> {
        let (_, models) = self.read.as_ref()?;
        models
            .iter()
            .find(|model| model.is_default)
            .map(|model| model.id.as_str())
    }

    /// `model` (its default when none) as it last listed it.
    pub(in crate::team) fn listed(&self, model: Option<&str>) -> Option<&AgentModel> {
        let (_, models) = self.read.as_ref()?;
        models.iter().find(|found| match model {
            Some(model) => found.id == model,
            None => found.is_default,
        })
    }

    #[cfg(test)]
    #[cfg(unix)]
    pub(in crate::team) fn set_read(&mut self, models: Vec<AgentModel>) {
        self.read = Some((Instant::now(), models));
    }

    /// The models it last listed that its sign-in takes; none until it did.
    pub(in crate::team) fn models(&self) -> Vec<AgentModel> {
        let read = self.read.as_ref();
        read.map(|(_, models)| self.usable(models))
            .unwrap_or_default()
    }

    /// Whether it ever listed its models.
    pub(in crate::team) fn is_read(&self) -> bool {
        self.read.is_some()
    }

    fn refuses(&self, model: &str) -> bool {
        self.sign_in == SignIn::ChatGpt && CHATGPT_REFUSES.contains(&model)
    }

    fn usable(&self, models: &[AgentModel]) -> Vec<AgentModel> {
        models
            .iter()
            .filter(|model| !self.refuses(&model.id))
            .cloned()
            .collect()
    }

    fn signed_in(&mut self, sign_in: SignIn) {
        if sign_in != SignIn::Unknown {
            self.sign_in = sign_in;
        }
    }
}

/// Whose models are asked for: an agent, registered or not yet.
#[derive(Debug, Clone, Copy)]
pub(in crate::team) struct Asked<'a> {
    pub(in crate::team) kind: HostAgentKind,
    /// Which catalog CLI a `cli` agent is.
    pub(in crate::team) cli: Option<&'static Cli>,
    pub(in crate::team) program: &'a Path,
    pub(in crate::team) codex_home: Option<&'a Path>,
}

impl<'a> Asked<'a> {
    pub(in crate::team) fn of(agent: &'a Agent) -> Self {
        Self {
            kind: agent.kind,
            cli: agent.cli,
            program: &agent.program,
            codex_home: agent.codex_home.as_deref(),
        }
    }

    /// What the answer is kept under: a Codex with a home of its own may be signed in
    /// otherwise, and offer other models.
    pub(in crate::team) fn key(&self) -> (String, PathBuf) {
        let what = self.cli.map_or_else(|| kind_name(self.kind), |cli| cli.id);
        let what = match self.codex_home {
            Some(home) => format!("{what} {}", home.display()),
            None => what.to_owned(),
        };
        (what, self.program.to_owned())
    }
}

/// What was listed for `agent`; what its program listed with the default home while its own
/// was never asked.
pub(in crate::team) fn offered_to<'a>(
    offered: &'a HashMap<(String, PathBuf), Offered>,
    agent: &Agent,
) -> Option<&'a Offered> {
    let asked = Asked::of(agent);
    let read = |asked: Asked<'_>| {
        let found = offered.get(&asked.key());
        found.filter(|offered| offered.is_read())
    };
    read(asked).or_else(|| {
        read(Asked {
            codex_home: None,
            ..asked
        })
    })
}

impl Team {
    /// `team.agentOptions`; works before the agent is registered.
    pub(crate) async fn agent_options(
        &self,
        query: AgentOptionsQuery,
    ) -> Result<AgentOptions, ApiError> {
        let home = super::registry::codex_home(query.kind, query.codex_home)?;
        let cli = program::cli(query.kind, query.cli.as_deref())
            .map_err(|reason| ApiError::invalid_request(reason).with_param("cli", "invalid"))?;
        let text = query.program.clone();
        let checked = tokio::task::spawn_blocking(move || program::program(&text))
            .await
            .map_err(|_| ApiError::internal("the program could not be checked"))?;
        let language = (self.language)();
        let program = match checked {
            Ok(program) => program,
            Err(reason) => {
                let path = PathBuf::from(&query.program);
                if !path.is_absolute() {
                    return Err(ApiError::invalid_request(reason).with_param("program", "invalid"));
                }
                let problem = super::program_problem(&path).unwrap_or(Problem::NotFound);
                return Ok(AgentOptions {
                    models: Vec::new(),
                    problem: Some(problem.text(language)),
                });
            }
        };
        let asked = Asked {
            kind: query.kind,
            cli,
            program: &program,
            codex_home: home.as_deref(),
        };
        Ok(match self.models_of(asked, query.refresh).await {
            Ok(models) => AgentOptions {
                models,
                problem: None,
            },
            Err(problem) => AgentOptions {
                models: Vec::new(),
                problem: Some(problem.text(language)),
            },
        })
    }

    /// What the agent offers, from the last five minutes unless `refresh`; nothing from a
    /// catalog CLI that has no list, whose models are typed.
    pub(in crate::team) async fn models_of(
        &self,
        asked: Asked<'_>,
        refresh: bool,
    ) -> Result<Vec<AgentModel>, Problem> {
        match (asked.kind, asked.cli) {
            (HostAgentKind::Gemini | HostAgentKind::Custom, _) => {
                return Err(Problem::NoModelList);
            }
            (_, Some(cli)) if cli.choices.list.is_none() => return Ok(Vec::new()),
            _ => {}
        }
        let key = asked.key();
        if !refresh
            && let Some(offered) = self
                .agent_options
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&key)
            && let Some((read_at, models)) = &offered.read
            && read_at.elapsed() < FRESH_FOR
        {
            return Ok(offered.usable(models));
        }
        let (models, sign_in) = self.ask(asked).await?;
        let mut options = self
            .agent_options
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let offered = options.entry(key).or_default();
        let before = offered.models();
        offered.signed_in(sign_in);
        offered.read = Some((Instant::now(), models));
        let usable = offered.models();
        drop(options);
        if usable != before {
            self.model_lists.send_replace(());
        }
        Ok(usable)
    }

    async fn ask(&self, asked: Asked<'_>) -> Result<(Vec<AgentModel>, SignIn), Problem> {
        let Asked {
            kind,
            cli,
            program,
            codex_home,
        } = asked;
        if let Some(cli) = cli {
            return Ok((self.ask_cli(cli, program).await?, SignIn::Unknown));
        }
        if kind == HostAgentKind::Antigravity {
            let models = self.ask_antigravity(program).await?;
            return Ok((models, SignIn::Unknown));
        }
        // An empty folder of its own: no project settings, nothing to read.
        let folder = tempfile::tempdir().map_err(|_| Problem::Unreadable)?;
        let args: Vec<String> = match kind {
            HostAgentKind::Codex => vec!["app-server".to_owned()],
            _ => models::CLAUDE_ASK.map(str::to_owned).to_vec(),
        };
        let launch = Launch {
            program: program.to_owned(),
            args,
            env: self.computer.environment_of(codex_home).await,
            cwd: folder.path().to_owned(),
        };
        let process = self
            .computer
            .spawn(&launch)
            .map_err(|_| Problem::Unreadable)?;
        let (answer, sign_in) = match kind {
            HostAgentKind::Codex => tokio::join!(
                converse(process, codex_opening(), ASK_LIMIT, codex_heard()),
                self.codex_sign_in(program, codex_home),
            ),
            _ => (
                converse(
                    process,
                    vec![models::claude_request()],
                    ASK_LIMIT,
                    claude_heard,
                )
                .await,
                SignIn::Unknown,
            ),
        };
        drop(folder);
        match answer {
            Ok(answer) => answer.map(|models| (models, sign_in)),
            Err(Failure::TimedOut) => Err(Problem::TimedOut),
            Err(Failure::Ended) => Err(Problem::Unreadable),
        }
    }
}

impl Team {
    /// `agy models` prints `id<TAB>label` lines; the efforts are the ones `--help` gives
    /// `--effort`, which every model takes.
    async fn ask_antigravity(&self, program: &Path) -> Result<Vec<AgentModel>, Problem> {
        let ask = |args: &'static [&'static str]| async move {
            match self.computer.check(program, args, ASK_LIMIT).await {
                Ok(ran) if ran.code == Some(0) => Ok(format!("{}\n{}", ran.stdout, ran.stderr)),
                Ok(ran) => Err(said_failure(&format!("{}\n{}", ran.stdout, ran.stderr))),
                Err(_) => Err(Problem::TimedOut),
            }
        };
        let listed = ask(&["models"]).await?;
        let help = ask(&["--help"]).await?;
        let models = models::antigravity(&listed, &help);
        if models.is_empty() {
            return Err(said_failure(&listed));
        }
        Ok(models)
    }

    /// The models a catalog CLI lists. It runs in an empty folder of its own: the settings of a
    /// project, and what a CLI leaves where it runs, are no part of this.
    async fn ask_cli(&self, cli: &'static Cli, program: &Path) -> Result<Vec<AgentModel>, Problem> {
        let cli = self.computer.as_installed(cli, program).await;
        let Some(list) = &cli.choices.list else {
            return Ok(Vec::new());
        };
        let folder = tempfile::tempdir().map_err(|error| {
            tracing::warn!(cli = cli.id, %error, "no folder to list its models in");
            Problem::Unreadable
        })?;
        let mut env = self.computer.environment().await;
        cli.environment(&mut env, folder.path(), Choice::default());
        let ran = self
            .computer
            .list_in(folder.path(), env, program, list.args, ASK_LIMIT)
            .await
            .map_err(|_| Problem::TimedOut)?;
        let models = cli.listed(&ran.stdout);
        if models.is_empty() {
            return Err(said_failure(&format!("{}\n{}", ran.stdout, ran.stderr)));
        }
        if ran.code != Some(0) {
            return Err(said_failure(&ran.stderr));
        }
        Ok(models)
    }
}

impl Team {
    /// `codex login status`; nothing it prints is kept.
    async fn codex_sign_in(&self, program: &Path, codex_home: Option<&Path>) -> SignIn {
        let env = self.computer.environment_of(codex_home).await;
        match self
            .computer
            .check_in(env, program, &["login", "status"], ASK_LIMIT)
            .await
        {
            Ok(ran) if ran.code == Some(0) => sign_in(&format!("{}\n{}", ran.stdout, ran.stderr)),
            _ => SignIn::Unknown,
        }
    }
}

/// `Logged in using ChatGPT`, `Logged in using an API key - sk-…`, or anything else.
fn sign_in(said: &str) -> SignIn {
    let said = said.to_lowercase();
    if said.contains("using chatgpt") {
        SignIn::ChatGpt
    } else if said.contains("using an api key") {
        SignIn::ApiKey
    } else {
        SignIn::Unknown
    }
}

pub(super) fn codex_opening() -> Vec<Value> {
    vec![json!({"id": 1, "method": "initialize", "params": {
        "clientInfo": {"name": "claude-manager", "version": cm_proto::VERSION}
    }})]
}

/// Follows Codex's answers: after `initialize`, `initialized` and the first page of models,
/// then the next pages.
fn codex_heard() -> impl FnMut(&Value) -> Heard<Result<Vec<AgentModel>, Problem>> {
    let mut models = Vec::new();
    move |message| {
        let Some(id) = message.get("id").and_then(Value::as_u64) else {
            return Heard::Wait;
        };
        if let Some(error) = message.get("error") {
            return Heard::Done(Err(failure(error)));
        }
        let Some(result) = message.get("result") else {
            return Heard::Wait;
        };
        if id == 1 {
            return Heard::Send(vec![
                json!({"method": "initialized"}),
                json!({"id": 2, "method": "model/list", "params": {}}),
            ]);
        }
        models.extend(models::codex(result));
        match result.get("nextCursor").and_then(Value::as_str) {
            Some(cursor) if id <= MAX_PAGES => Heard::Send(vec![json!({
                "id": id + 1, "method": "model/list", "params": {"cursor": cursor}
            })]),
            _ => Heard::Done(Ok(std::mem::take(&mut models))),
        }
    }
}

/// Claude Code's answer to [`models::claude_request`]; only its `models` are read.
fn claude_heard(message: &Value) -> Heard<Result<Vec<AgentModel>, Problem>> {
    match models::claude_answer(message) {
        None => Heard::Wait,
        Some(Err(error)) => Heard::Done(Err(failure(error))),
        Some(Ok(answer)) => {
            let found = models::claude(answer);
            Heard::Done(Ok(found.into_iter().map(|found| found.model).collect()))
        }
    }
}

/// An error the agent answered with: signed out, or anything else.
fn failure(error: &Value) -> Problem {
    said_failure(
        error
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| error.as_str())
            .unwrap_or_default(),
    )
}

/// What the agent printed when it failed: signed out, or anything else.
fn said_failure(said: &str) -> Problem {
    let text = said.to_lowercase();
    let is_signed_out = ["login", "log in", "not logged", "unauthorized", "auth"]
        .iter()
        .any(|phrase| text.contains(phrase));
    if is_signed_out {
        Problem::SignedOut
    } else {
        Problem::Unreadable
    }
}

/// The problem's text for the lead.
pub(in crate::team) fn english(problem: &Problem) -> String {
    problem.text(Language::En)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_is_asked_step_by_step() {
        let mut heard = codex_heard();
        assert!(matches!(
            heard(&json!({"method": "configWarning", "params": {}})),
            Heard::Wait
        ));
        let Heard::Send(next) = heard(&json!({"id": 1, "result": {"userAgent": "x"}})) else {
            panic!("asks for the models next");
        };
        assert_eq!(next[0], json!({"method": "initialized"}));
        assert_eq!(next[1]["method"], "model/list");
        let page = |id: u64, model: &str, cursor: Value| json!({"id": id, "result": {"data": [{"id": model, "hidden": false}], "nextCursor": cursor}});
        let Heard::Send(more) = heard(&page(2, "gpt-a", json!("c2"))) else {
            panic!("follows the next page");
        };
        assert_eq!(more[0]["params"]["cursor"], "c2");
        let Heard::Done(Ok(models)) = heard(&page(3, "gpt-b", Value::Null)) else {
            panic!("done");
        };
        assert_eq!(models.len(), 2);
        let mut signed_out = codex_heard();
        assert!(matches!(
            signed_out(&json!({"id": 1, "error": {"message": "Not logged in; run codex login"}})),
            Heard::Done(Err(Problem::SignedOut))
        ));
    }

    #[test]
    fn codex_says_how_it_is_signed_in() {
        assert_eq!(sign_in("\nLogged in using ChatGPT\n"), SignIn::ChatGpt);
        assert_eq!(
            sign_in("Logged in using an API key - sk-proj-***ABCD\n"),
            SignIn::ApiKey
        );
        assert_eq!(sign_in("{\"loggedIn\": true}"), SignIn::Unknown);
    }

    #[test]
    fn models_a_chatgpt_sign_in_refuses_are_left_out() {
        let model = |id: &str| AgentModel {
            id: id.into(),
            model: None,
            label: id.into(),
            description: None,
            efforts: Vec::new(),
            default_effort: None,
            tiers: Vec::new(),
            is_default: false,
        };
        let listed = [model("gpt-6-sol"), model("gpt-5.5"), model("gpt-x")];
        let ids = |offered: &Offered| -> Vec<String> {
            offered
                .usable(&listed)
                .into_iter()
                .map(|model| model.id)
                .collect()
        };
        let mut offered = Offered::default();
        assert_eq!(ids(&offered), ["gpt-6-sol", "gpt-5.5", "gpt-x"]);
        offered.signed_in(SignIn::ChatGpt);
        assert_eq!(ids(&offered), ["gpt-6-sol", "gpt-x"]);
        offered.signed_in(SignIn::Unknown);
        assert_eq!(
            ids(&offered),
            ["gpt-6-sol", "gpt-x"],
            "an unreadable sign-in changes nothing"
        );
        offered.signed_in(SignIn::ApiKey);
        assert_eq!(ids(&offered), ["gpt-6-sol", "gpt-5.5", "gpt-x"]);
    }

    #[test]
    fn claude_codes_answer_is_matched_by_its_request() {
        assert!(matches!(
            claude_heard(&json!({"type": "system", "subtype": "init"})),
            Heard::Wait
        ));
        assert!(matches!(
            claude_heard(
                &json!({"type": "control_response", "response": {"request_id": "other", "subtype": "success"}})
            ),
            Heard::Wait
        ));
        let answer = json!({"type": "control_response", "response": {"request_id": "cm-models",
        "subtype": "success", "response": {"account": {"email": "x"}, "models": [
            {"value": "opus", "displayName": "Opus", "supportsEffort": true, "supportedEffortLevels": ["high"]}
        ]}}});
        let Heard::Done(Ok(models)) = claude_heard(&answer) else {
            panic!("answered");
        };
        assert_eq!(models[0].id, "opus");
        assert!(matches!(
            claude_heard(
                &json!({"type": "control_response", "response": {"request_id": "cm-models",
                "subtype": "error", "error": "boom"}})
            ),
            Heard::Done(Err(Problem::Unreadable))
        ));
    }
}
