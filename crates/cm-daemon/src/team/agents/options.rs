//! The models an agent on this computer offers, asked of the agent itself
//! (`team.agentOptions`): Codex through `codex app-server` (`initialize`, `initialized`,
//! `model/list`), Claude Code through its stream-json `initialize` request, which uses no
//! model, Antigravity CLI through `agy models` and the efforts its `--help` lists. Each answer
//! is kept for five minutes per kind and program. Codex lists models its sign-in may not
//! take: those known to need an API key are left out under a ChatGPT sign-in, as is any model
//! a task found refused (`run.rs`), until the sign-in changes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::time::Duration;

use cm_model::Language;
use cm_proto::{AgentModel, AgentOptions, AgentOptionsQuery, ApiError, HostAgentKind};
use serde_json::{Value, json};
use tokio::time::Instant;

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
const REQUEST: &str = "cm-models";
/// Models Codex lists but refuses under a ChatGPT sign-in, as it said with `model_not_found`:
/// "not supported when using Codex with a ChatGPT account".
const CHATGPT_REFUSES: &[&str] = &["gpt-5.5"];
/// Most refused models remembered per agent program.
const MAX_REFUSED: usize = 64;
/// Claude Code without the user's MCP servers and without keeping a conversation.
pub(in crate::team) const CLAUDE_ASK: [&str; 7] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--strict-mcp-config",
];

/// How Codex is signed in, as `codex login status` says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::team) enum SignIn {
    #[default]
    Unknown,
    ChatGpt,
    ApiKey,
}

/// What an agent program offered and when it said so, its sign-in then, and the models tasks
/// found it refuses.
#[derive(Debug, Default)]
pub(in crate::team) struct Offered {
    read: Option<(Instant, Vec<AgentModel>)>,
    sign_in: SignIn,
    refused: BTreeSet<String>,
}

impl Offered {
    fn refuses(&self, model: &str) -> bool {
        self.refused.contains(model)
            || (self.sign_in == SignIn::ChatGpt && CHATGPT_REFUSES.contains(&model))
    }

    fn usable(&self, models: &[AgentModel]) -> Vec<AgentModel> {
        models
            .iter()
            .filter(|model| !self.refuses(&model.id))
            .cloned()
            .collect()
    }

    /// Another sign-in may take what this one refused.
    fn signed_in(&mut self, sign_in: SignIn) {
        if sign_in == SignIn::Unknown {
            return;
        }
        if self.sign_in != SignIn::Unknown && self.sign_in != sign_in {
            self.refused.clear();
        }
        self.sign_in = sign_in;
    }
}

impl Team {
    /// `team.agentOptions`; works before the agent is registered.
    pub(crate) async fn agent_options(
        &self,
        query: AgentOptionsQuery,
    ) -> Result<AgentOptions, ApiError> {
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
        Ok(
            match self.models_of(query.kind, &program, query.refresh).await {
                Ok(models) => AgentOptions {
                    models,
                    problem: None,
                },
                Err(problem) => AgentOptions {
                    models: Vec::new(),
                    problem: Some(problem.text(language)),
                },
            },
        )
    }

    /// What the agent offers, from the last five minutes unless `refresh`.
    pub(in crate::team) async fn models_of(
        &self,
        kind: HostAgentKind,
        program: &Path,
        refresh: bool,
    ) -> Result<Vec<AgentModel>, Problem> {
        if matches!(
            kind,
            HostAgentKind::Gemini | HostAgentKind::Custom | HostAgentKind::Cli
        ) {
            return Err(Problem::NoModelList);
        }
        let key = (kind_name(kind).to_owned(), program.to_owned());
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
        let (models, sign_in) = self.ask(kind, program).await?;
        let mut options = self
            .agent_options
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let offered = options.entry(key).or_default();
        offered.signed_in(sign_in);
        let usable = offered.usable(&models);
        offered.read = Some((Instant::now(), models));
        Ok(usable)
    }

    /// Remembers that a task found `agent` refuses `model` as it is signed in now.
    pub(in crate::team) fn refuse_model(&self, agent: &Agent, model: &str) {
        let key = (kind_name(agent.kind).to_owned(), agent.program.clone());
        let mut options = self
            .agent_options
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let refused = &mut options.entry(key).or_default().refused;
        if refused.len() < MAX_REFUSED {
            refused.insert(model.to_owned());
        }
    }

    /// The model the user set for `agent`, unless it is one the agent refuses.
    pub(in crate::team) fn default_model(&self, agent: &Agent) -> Option<String> {
        let model = agent.model.as_deref()?;
        let key = (kind_name(agent.kind).to_owned(), agent.program.clone());
        let is_refused = self
            .agent_options
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .is_some_and(|offered| offered.refuses(model));
        (!is_refused).then(|| model.to_owned())
    }

    async fn ask(
        &self,
        kind: HostAgentKind,
        program: &Path,
    ) -> Result<(Vec<AgentModel>, SignIn), Problem> {
        if kind == HostAgentKind::Antigravity {
            let models = self.ask_antigravity(program).await?;
            return Ok((models, SignIn::Unknown));
        }
        // An empty folder of its own: no project settings, nothing to read.
        let folder = tempfile::tempdir().map_err(|_| Problem::Unreadable)?;
        let args: Vec<String> = match kind {
            HostAgentKind::Codex => vec!["app-server".to_owned()],
            _ => CLAUDE_ASK
                .iter()
                .copied()
                .chain(["--no-session-persistence"])
                .map(str::to_owned)
                .collect(),
        };
        let launch = Launch {
            program: program.to_owned(),
            args,
            env: self.computer.environment().await,
            cwd: folder.path().to_owned(),
            verbatim: None,
        };
        let process = self
            .computer
            .spawn(&launch)
            .map_err(|_| Problem::Unreadable)?;
        let (answer, sign_in) = match kind {
            HostAgentKind::Codex => tokio::join!(
                converse(process, codex_opening(), ASK_LIMIT, codex_heard()),
                self.codex_sign_in(program),
            ),
            _ => (
                converse(process, vec![claude_request()], ASK_LIMIT, claude_heard).await,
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
}

impl Team {
    /// `codex login status`; nothing it prints is kept.
    async fn codex_sign_in(&self, program: &Path) -> SignIn {
        match self
            .computer
            .check(program, &["login", "status"], ASK_LIMIT)
            .await
        {
            Ok(ran) if ran.code == Some(0) => sign_in(&format!("{}\n{}", ran.stdout, ran.stderr)),
            _ => SignIn::Unknown,
        }
    }
}

/// A model to ask for once the agent's own default was refused, from what its sign-in offers
/// (`usable`, refused models left out): the one it marks as its default, else the first. The
/// task's `effort` stays while that model takes it; otherwise the model's own. `None` when the
/// sign-in offers no model.
pub(in crate::team) fn pick_usable(
    usable: &[AgentModel],
    effort: Option<&str>,
) -> Option<(String, Option<String>)> {
    let model = usable
        .iter()
        .find(|model| model.is_default)
        .or_else(|| usable.first())?;
    let effort = if model.efforts.is_empty() {
        None
    } else {
        effort
            .filter(|effort| model.efforts.iter().any(|takes| takes == effort))
            .map(str::to_owned)
            .or_else(|| model.default_effort.clone())
    };
    Some((model.id.clone(), effort))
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

fn codex_opening() -> Vec<Value> {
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

pub(in crate::team) fn claude_request() -> Value {
    json!({"type": "control_request", "request_id": REQUEST, "request": {"subtype": "initialize"}})
}

/// Claude Code's answer to [`claude_request`]; only its `models` are read.
pub(in crate::team) fn claude_heard(message: &Value) -> Heard<Result<Vec<AgentModel>, Problem>> {
    if message.get("type").and_then(Value::as_str) != Some("control_response") {
        return Heard::Wait;
    }
    let Some(response) = message.get("response") else {
        return Heard::Wait;
    };
    if response.get("request_id").and_then(Value::as_str) != Some(REQUEST) {
        return Heard::Wait;
    }
    if response.get("subtype").and_then(Value::as_str) != Some("success") {
        return Heard::Done(Err(failure(response.get("error").unwrap_or(&Value::Null))));
    }
    Heard::Done(Ok(models::claude(
        response.get("response").unwrap_or(&Value::Null),
    )))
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

/// The problem's text for the main account's Claude Code.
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
    fn after_its_default_is_refused_the_sign_ins_default_or_first_model_is_asked_for() {
        let model =
            |id: &str, efforts: &[&str], default: Option<&str>, is_default: bool| AgentModel {
                id: id.into(),
                label: id.into(),
                description: None,
                efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
                default_effort: default.map(str::to_owned),
                is_default,
            };
        let listed = [
            model("gpt-5.4", &["low", "medium", "high"], Some("medium"), false),
            model("gpt-5.4-mini", &["low", "medium"], Some("low"), true),
        ];
        assert_eq!(
            pick_usable(&listed, Some("high")),
            Some(("gpt-5.4-mini".into(), Some("low".into()))),
            "its default; an effort it does not take becomes its own"
        );
        assert_eq!(
            pick_usable(&listed[..1], Some("high")),
            Some(("gpt-5.4".into(), Some("high".into()))),
            "else the first; an effort it takes stays"
        );
        assert_eq!(
            pick_usable(&listed[..1], None),
            Some(("gpt-5.4".into(), Some("medium".into())))
        );
        assert_eq!(
            pick_usable(&[model("plain", &[], None, false)], Some("high")),
            Some(("plain".into(), None)),
            "a model that takes no effort gets none"
        );
        assert_eq!(pick_usable(&[], Some("high")), None, "nothing to promise");
    }

    #[test]
    fn refused_models_are_left_out_until_the_sign_in_changes() {
        let model = |id: &str| AgentModel {
            id: id.into(),
            label: id.into(),
            description: None,
            efforts: Vec::new(),
            default_effort: None,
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
        offered.refused.insert("gpt-x".into());
        assert_eq!(ids(&offered), ["gpt-6-sol", "gpt-5.5"]);
        offered.signed_in(SignIn::ChatGpt);
        assert_eq!(
            ids(&offered),
            ["gpt-6-sol"],
            "kept once the sign-in is known"
        );
        offered.signed_in(SignIn::Unknown);
        assert_eq!(
            ids(&offered),
            ["gpt-6-sol"],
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
        let answer = json!({"type": "control_response", "response": {"request_id": REQUEST,
        "subtype": "success", "response": {"account": {"email": "x"}, "models": [
            {"value": "opus", "displayName": "Opus", "supportsEffort": true, "supportedEffortLevels": ["high"]}
        ]}}});
        let Heard::Done(Ok(models)) = claude_heard(&answer) else {
            panic!("answered");
        };
        assert_eq!(models[0].id, "opus");
        assert!(matches!(
            claude_heard(
                &json!({"type": "control_response", "response": {"request_id": REQUEST,
                "subtype": "error", "error": "boom"}})
            ),
            Heard::Done(Err(Problem::Unreadable))
        ));
    }
}
