//! Codex's own account of its usage limits: `codex app-server`'s `account/rateLimits/read`, in
//! the same short conversation `team.agentOptions` has with it for models (`options.rs`), run
//! with the agent's environment (its Codex home, when it has one) in an empty folder of its
//! own. The answer is read by
//! `agent_quota::codex_server`; nothing it says is logged.

use std::path::Path;

use serde_json::{Value, json};

use super::options::{ASK_LIMIT, codex_opening};
use super::process::Launch;
use crate::team::Team;
use crate::team::converse::{Heard, converse};

impl Team {
    /// The environment agents start with (`Computer::environment`), for reading their usage.
    pub(in crate::team) async fn agent_environment(&self) -> Vec<(String, String)> {
        self.computer.environment().await
    }

    /// The user's home folder, where agents keep their sign-ins and records.
    pub(in crate::team) fn user_home(&self) -> &Path {
        self.computer.home()
    }

    /// The `result` of `account/rateLimits/read` from the Codex at `program`; `None` when it
    /// could not start, answered an error (signed in with an API key, signed out), or did not
    /// answer in time.
    pub(in crate::team) async fn ask_codex_limits(
        &self,
        program: &Path,
        codex_home: Option<&Path>,
    ) -> Option<Value> {
        let folder = tempfile::tempdir().ok()?;
        let launch = Launch {
            program: program.to_owned(),
            args: vec!["app-server".to_owned()],
            env: self.computer.environment_of(codex_home).await,
            cwd: folder.path().to_owned(),
        };
        let process = self.computer.spawn(&launch).ok()?;
        let answer = converse(process, codex_opening(), ASK_LIMIT, limits_heard).await;
        drop(folder);
        answer.ok().flatten()
    }
}

/// After `initialize`: `initialized` and the read, without the reset credits' details.
fn limits_heard(message: &Value) -> Heard<Option<Value>> {
    let Some(id) = message.get("id").and_then(Value::as_u64) else {
        return Heard::Wait;
    };
    if message.get("error").is_some() {
        return Heard::Done(None);
    }
    let Some(result) = message.get("result") else {
        return Heard::Wait;
    };
    match id {
        1 => Heard::Send(vec![
            json!({"method": "initialized"}),
            json!({
                "id": 2,
                "method": "account/rateLimits/read",
                "params": {"excludeResetCreditDetails": true},
            }),
        ]),
        _ => Heard::Done(Some(result.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_the_limits_after_initialize_and_takes_the_answer() {
        let Heard::Send(sent) = limits_heard(&json!({"id": 1, "result": {"userAgent": "codex"}}))
        else {
            panic!("initialize is answered with the read");
        };
        assert_eq!(sent[1]["method"], "account/rateLimits/read");
        assert_eq!(sent[1]["params"]["excludeResetCreditDetails"], true);
        assert!(matches!(
            limits_heard(&json!({"method": "account/rateLimits/updated", "params": {}})),
            Heard::Wait
        ));
        let Heard::Done(Some(result)) =
            limits_heard(&json!({"id": 2, "result": {"rateLimits": {}}}))
        else {
            panic!("the read's result is the answer");
        };
        assert!(result.get("rateLimits").is_some());
        assert!(matches!(
            limits_heard(&json!({"id": 2, "error": {"message": "codex account required"}})),
            Heard::Done(None)
        ));
    }
}
