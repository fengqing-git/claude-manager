//! One reading: Claude Code is started in the account's Linux, asked what it offers the way an
//! editor's extension asks (`initialize`), and ends as its standard input does. No message is
//! sent, so no model runs and nothing is used up.

use std::time::Duration;

use cm_instance::EnginePlace;
use serde_json::Value;

use super::list::Reading;
use super::own_runs::OwnRuns;
use crate::runtime::{Account, ClaudeQuestion};
use crate::team::models;

/// For all of it, starting Claude Code included.
const TIME: Duration = Duration::from_secs(15);
/// The answer names every command, skill and agent of the account too.
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
/// Neither the person's hooks nor their plugins' run. An organization's managed settings apply
/// all the same, its hooks and its limits on the models among them.
const SETTINGS: &str = r#"{"disableAllHooks":true}"#;

/// Why a reading brought no list, without Claude Code's words.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Unread {
    pub(super) why: String,
    /// Claude Code did answer: this version of it has no list to give.
    pub(super) is_answer: bool,
}

impl From<String> for Unread {
    fn from(why: String) -> Self {
        Self {
            why,
            is_answer: false,
        }
    }
}

fn arguments(session: &str) -> Vec<String> {
    models::CLAUDE_ASK
        .into_iter()
        .chain(["--settings", SETTINGS, "--session-id", session])
        .map(str::to_owned)
        .collect()
}

/// What Claude Code offers as signed in at `place`, or why it did not say, without its words.
pub(super) async fn read(
    account: &Account,
    place: EnginePlace,
    runs: &OwnRuns,
) -> Result<Reading, Unread> {
    let run = runs.begin();
    let output = account
        .ask_claude(ClaudeQuestion {
            args: arguments(run.session()),
            place,
            input: format!("{}\n", models::claude_request()),
            limit: MAX_OUTPUT,
            time: TIME,
        })
        .await?;
    answer(&output)
}

fn answer(output: &[u8]) -> Result<Reading, Unread> {
    let lines = output.split(|byte| *byte == b'\n');
    let answered = lines
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find_map(|line| {
            models::claude_answer(&line).map(|answer| match answer {
                Ok(answer) => {
                    Reading::of(&models::claude(answer)).ok_or("its answer lists no models")
                }
                Err(_) => Err("it answered with an error"),
            })
        });
    match answered {
        Some(answer) => answer.map_err(|why| Unread {
            why: why.to_owned(),
            is_answer: true,
        }),
        None => Err("it gave no answer".to_owned().into()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn asks_without_hooks_servers_or_a_record_and_sends_no_message() {
        let arguments = arguments("0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b");
        for flag in ["-p", "--no-session-persistence", "--strict-mcp-config"] {
            assert!(arguments.iter().any(|given| given == flag), "{flag}");
        }
        let after = |flag: &str| {
            let at = arguments.iter().position(|given| given == flag).unwrap();
            arguments[at + 1].as_str()
        };
        assert_eq!(after("--settings"), r#"{"disableAllHooks":true}"#);
        assert_eq!(
            after("--session-id"),
            "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b"
        );
        let request = models::claude_request();
        assert_eq!(request["type"], "control_request", "never a user message");
    }

    #[test]
    fn an_answer_among_other_lines_is_read_and_a_missing_one_is_said() {
        let line = |response: Value| {
            json!({"type": "control_response", "response": {
                "request_id": models::claude_request()["request_id"], "subtype": "success",
                "response": response
            }})
        };
        let listed = line(json!({"models": [{"value": "opus", "displayName": "Opus"}]}));
        let output = format!("not json\n{}\n{listed}\n", json!({"type": "system"}));
        assert_eq!(answer(output.as_bytes()).unwrap().len(), 1);
        for (output, why, is_answer) in [
            (String::new(), "no answer", false),
            (line(json!({"commands": []})).to_string(), "no models", true),
            ("error: unknown option".to_owned(), "no answer", false),
        ] {
            let said = answer(output.as_bytes()).unwrap_err();
            assert!(said.why.contains(why), "{said:?}");
            assert_eq!(said.is_answer, is_answer, "{said:?}");
        }
    }
}
