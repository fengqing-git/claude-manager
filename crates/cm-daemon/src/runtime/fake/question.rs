//! What the daemon asks a simulated account's Claude Code itself: the test's scripted `claude`
//! answers, where there is one.

use std::process::Stdio;

use cm_instance::EnginePlace;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use super::FakeAccount;
use super::command::check_executable;
use super::engines::SECOND;
use crate::runtime::ClaudeQuestion;

impl FakeAccount {
    pub(crate) async fn ask_claude(&self, question: ClaudeQuestion) -> Result<Vec<u8>, String> {
        let program = self
            .runtime
            .scripted_claude
            .as_deref()
            .and_then(|program| check_executable(program).ok())
            .ok_or("a simulated account runs no programs")?;
        let mut command = Command::new(program);
        command
            .args(&question.args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if question.place == EnginePlace::Second {
            command.env("CLAUDE_CONFIG_DIR", SECOND);
        }
        let mut child =
            cm_platform::spawn_child(&mut command).map_err(|error| error.to_string())?;
        let run = async {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(question.input.as_bytes()).await;
            }
            let mut output = Vec::new();
            if let Some(stdout) = child.stdout.take() {
                let _ = stdout
                    .take(question.limit as u64)
                    .read_to_end(&mut output)
                    .await;
            }
            output
        };
        tokio::time::timeout(question.time, run)
            .await
            .map_err(|_| "it took too long".to_owned())
    }
}
