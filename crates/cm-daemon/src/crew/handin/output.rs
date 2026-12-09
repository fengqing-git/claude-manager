//! Reading what the person's commands print. It is untrusted: only the JSON line that answers is
//! looked at, every value in it is checked and bounded, and lines that look like secrets are left
//! out of what is kept.

use cm_proto::{CrewBranchState, CrewHandInState, MAX_CREW_HAND_IN_REASON_CHARS};
use serde_json::Value;

use super::command::Ran;
use crate::crew::git::is_object_id;
use crate::team::stream;

const MAX_ID_CHARS: usize = 200;
const LEFT_OUT: &str = "(a line that looks like it holds a secret is left out)";

/// How the status command says a hand-in stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Status {
    pub(super) state: CrewHandInState,
    pub(super) position: Option<u32>,
    pub(super) reason: Option<String>,
    pub(super) commit: Option<String>,
    /// How the work branch stands, when it says.
    pub(super) branch: Option<CrewBranchState>,
}

/// The JSON object with `key` in `stdout`: all of it, or its last line that is one.
fn answer(stdout: &str, key: &str) -> Option<Value> {
    let object = |text: &str| {
        let text = text.trim();
        text.starts_with('{')
            .then(|| serde_json::from_str::<Value>(text).ok())
            .flatten()
            .filter(|value| value.get(key).is_some())
    };
    object(stdout).or_else(|| stdout.lines().rev().find_map(object))
}

/// The project's own id of a hand-in, from a line `{"id": …}`.
pub(super) fn hand_in_id(stdout: &str) -> Option<String> {
    let id = match answer(stdout, "id")?.get("id")? {
        Value::String(id) => id.clone(),
        Value::Number(id) => id.to_string(),
        _ => return None,
    };
    let id = stream::clean(&id, MAX_ID_CHARS);
    (!id.is_empty()).then_some(id)
}

/// `{"state": "queued|verifying|merged|rejected", "position": n, "reason": …, "commit": …,
/// "branch": "green|red"}`.
pub(super) fn status(stdout: &str) -> Result<Status, String> {
    let found = answer(stdout, "state").ok_or("it printed no JSON with a state")?;
    let state = match found.get("state").and_then(Value::as_str) {
        Some("queued") => CrewHandInState::Queued,
        Some("verifying") => CrewHandInState::Verifying,
        Some("merged") => CrewHandInState::Merged,
        Some("rejected") => CrewHandInState::Rejected,
        _ => return Err("its state is not queued, verifying, merged or rejected".into()),
    };
    let commit = found
        .get("commit")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|commit| !commit.is_empty());
    if commit.is_some_and(|commit| !is_object_id(commit)) {
        return Err("its commit is not a commit id".into());
    }
    Ok(Status {
        state,
        position: found
            .get("position")
            .and_then(Value::as_u64)
            .and_then(|position| u32::try_from(position).ok()),
        reason: found
            .get("reason")
            .and_then(Value::as_str)
            .map(reason)
            .filter(|reason| !reason.is_empty()),
        commit: commit.map(str::to_owned),
        branch: match found.get("branch").and_then(Value::as_str) {
            Some("green") => Some(CrewBranchState::Green),
            Some("red") => Some(CrewBranchState::Red),
            _ => None,
        },
    })
}

/// Words from a command, as they are kept: its last lines, without control characters or lines
/// that look like secrets.
pub(super) fn reason(text: &str) -> String {
    let lines: Vec<String> = crate::teams::secrets::marked(text.lines())
        .into_iter()
        .map(|(line, is_secret)| {
            if is_secret {
                LEFT_OUT.to_owned()
            } else {
                stream::clean(line, MAX_CREW_HAND_IN_REASON_CHARS)
            }
        })
        .filter(|line| !line.is_empty())
        .collect();
    let joined = lines.join("\n");
    let count = joined.chars().count();
    if count <= MAX_CREW_HAND_IN_REASON_CHARS {
        return joined;
    }
    let skipped = count - (MAX_CREW_HAND_IN_REASON_CHARS - 1);
    std::iter::once('…')
        .chain(joined.chars().skip(skipped))
        .collect()
}

/// Why a command that did not exit with 0 failed: its code and the end of what it said.
pub(super) fn failure(ran: &Ran) -> String {
    let code = ran.code.map_or_else(
        || "was ended by a signal".to_owned(),
        |code| format!("ended with exit code {code}"),
    );
    let said = if ran.stderr.trim().is_empty() {
        &ran.stdout
    } else {
        &ran.stderr
    };
    let said = reason(said);
    if said.is_empty() {
        format!("the command {code}")
    } else {
        reason(&format!("the command {code}:\n{said}"))
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn the_hand_in_id_is_the_last_json_line_that_has_one() {
        let printed = "Pushing…\n{\"id\": \"old\"}\n{\"id\": 42, \"url\": \"x\"}\nbye {\n";
        assert_eq!(hand_in_id(printed).as_deref(), Some("42"));
        assert_eq!(
            hand_in_id("{\n  \"id\": \"a\\tb\"\n}\n").as_deref(),
            Some("a b")
        );
        for none in ["", "ok", "{\"id\": []}", "{\"id\": \"\"}", "[1]"] {
            assert_eq!(hand_in_id(none), None, "{none}");
        }
    }

    #[test]
    fn a_status_is_checked_before_it_is_believed() {
        let found = status("{\"state\":\"queued\",\"position\":3}").unwrap();
        assert_eq!(
            (found.state, found.position),
            (CrewHandInState::Queued, Some(3))
        );
        let found = status(
            "checking\n{\"state\":\"merged\",\"commit\":\"0123abc\",\"reason\":\"\",\"position\":-1}",
        )
        .unwrap();
        assert_eq!(found.commit.as_deref(), Some("0123abc"));
        assert_eq!((found.reason, found.position), (None, None));
        assert_eq!(found.branch, None);
        let said = |branch: &str| {
            status(&format!("{{\"state\":\"queued\",\"branch\":{branch}}}"))
                .unwrap()
                .branch
        };
        assert_eq!(said("\"red\""), Some(CrewBranchState::Red));
        assert_eq!(said("\"green\""), Some(CrewBranchState::Green));
        assert_eq!(said("\"GREEN\""), None, "only the words it knows");
        assert_eq!(said("true"), None);
        for bad in [
            "",
            "{}",
            "{\"state\":\"done\"}",
            "{\"state\":\"merged\",\"commit\":\"HEAD\"}",
            "{\"state\":\"merged\",\"commit\":\"--all\"}",
        ] {
            assert!(status(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reasons_keep_their_end_and_no_secrets() {
        let said = reason("line one\u{7}\n\nremote: password=hunter2hunter2\nerror: rejected");
        assert_eq!(said, format!("line one\n{LEFT_OUT}\nerror: rejected"));
        let long = reason(&format!("{}\nthe end", "x ".repeat(2000)));
        assert_eq!(long.chars().count(), MAX_CREW_HAND_IN_REASON_CHARS);
        assert!(long.starts_with('…') && long.ends_with("the end"));
    }

    #[test]
    fn a_reason_leaves_out_every_line_of_a_private_key() {
        let body = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7";
        let said = reason(&format!(
            "-----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----\nerror: rejected"
        ));
        assert!(!said.contains(body), "{said}");
        assert!(said.ends_with("error: rejected"), "{said}");
        // The end of a long output that begins inside the key.
        let said = reason(&format!(
            "{body}\n-----END PRIVATE KEY-----\nerror: rejected"
        ));
        assert!(!said.contains(body), "{said}");
    }

    #[test]
    fn a_failure_says_the_code_and_what_was_said() {
        let ran = Ran {
            code: Some(2),
            stdout: "out".into(),
            is_stdout_cut: false,
            stderr: "queue is closed\n".into(),
        };
        assert_eq!(
            failure(&ran),
            "the command ended with exit code 2:\nqueue is closed"
        );
        let quiet = Ran {
            code: None,
            stderr: String::new(),
            stdout: String::new(),
            ..ran
        };
        assert_eq!(failure(&quiet), "the command was ended by a signal");
    }
}
