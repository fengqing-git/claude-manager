//! A task's own `task` tools as its worker reaches them: the MCP connection `cm team-task`
//! carries, newline-delimited JSON-RPC over the daemon's byte tunnel.

use bytes::Bytes;
use cm_client::SshTunnel;
use cm_proto::TeamJobState;
use serde_json::{Value, json};

use super::Factory;
use super::daemon::Daemon;
use super::worker::Run;

pub struct TaskTools {
    tunnel: SshTunnel,
    pending: Vec<u8>,
    next_id: u64,
}

impl TaskTools {
    /// `job` and `token` from the server name a run in an account gets.
    pub fn parse_server(server: &str) -> (String, String) {
        let rest = server.rsplit_once(':').map_or(server, |(_, rest)| rest);
        let parts: Vec<&str> = rest.rsplit('/').take(2).collect();
        (parts[1].to_owned(), parts[0].to_owned())
    }

    /// `job` and `token` from Codex's `-c mcp_servers.task.args=['team-task','<job>','<token>']`.
    pub fn from_codex_args(args: &[String]) -> (String, String) {
        let setting = args
            .iter()
            .find(|arg| arg.starts_with("mcp_servers.task.args="))
            .expect("Codex gets the task tools");
        let quoted: Vec<&str> = setting.split('\'').skip(1).step_by(2).collect();
        (quoted[1].to_owned(), quoted[2].to_owned())
    }

    pub async fn connect(daemon: &Daemon, job: &str, token: &str) -> Self {
        let tunnel = cm_client::connect_task_tools(&daemon.options(), job, token)
            .await
            .unwrap();
        let mut tools = Self {
            tunnel,
            pending: Vec::new(),
            next_id: 1,
        };
        tools
            .request(
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {},
                    "clientInfo": {"name": "test", "version": "1"}}),
            )
            .await;
        tools
            .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        tools
    }

    async fn send(&self, message: Value) {
        let line = format!("{message}\n");
        self.tunnel
            .control()
            .send_input(Bytes::from(line))
            .await
            .unwrap();
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.pending.drain(..=end).collect();
                let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                    continue;
                };
                if message["id"] == id {
                    return message;
                }
            }
            let chunk = self
                .tunnel
                .next_chunk()
                .await
                .expect("the tools stay open")
                .unwrap();
            self.pending.extend_from_slice(&chunk);
        }
    }

    /// Calls tool `name`; the `tools/call` result.
    pub async fn call(&mut self, name: &str, arguments: Value) -> Value {
        let answer = self
            .request("tools/call", json!({"name": name, "arguments": arguments}))
            .await;
        answer["result"].clone()
    }
}

/// Plays the worker of a run asking `to` through its `task` tools: the ask is a step, which
/// the run finishes before it pauses. The question's id.
pub async fn ask(factory: &Factory, run: &mut Run, job: &str, to: &str) -> String {
    let (task_job, token) = match &run.server {
        Some(server) => TaskTools::parse_server(server),
        None => TaskTools::from_codex_args(&run.args),
    };
    assert_eq!(task_job, job);
    let mut tools = TaskTools::connect(factory.daemon(), &task_job, &token).await;
    run.step("ask-1", "mcp__task__ask");
    factory.until(job, "a step", |job| job.step.is_some()).await;
    let answer = tools
        .call(
            "ask",
            json!({"question": "Which port should the server use?", "to": to,
                "kind": "decision", "options": ["8080", "9090"],
                "evidence": "Both appear in the docs."}),
        )
        .await;
    assert_eq!(answer["isError"], false, "{answer}");
    assert!(answer.to_string().contains("asked"), "{answer}");
    let asking = factory.job(job).await;
    let question = asking.question.clone().expect("the open question");
    assert_eq!(serde_json::to_value(question.to).unwrap(), to);
    assert_eq!(question.options, ["8080", "9090"]);
    assert!(
        run.signals().is_empty(),
        "the step under way finishes first"
    );
    run.step_done("ask-1");
    assert_eq!(run.until_ended().await, 130, "the run stops after the step");
    factory.until_state(job, TeamJobState::WaitingAnswer).await;
    question.id
}
