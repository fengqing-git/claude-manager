//! 監工's `memory_read` and `memory_write`: the team memory (團隊記憶) every member reads with
//! its task, checked as `teams.setMemory` checks it (no secrets, at most 32 KiB, the revision
//! it read), written as the lead's.

use std::sync::Arc;

use cm_proto::{ErrorCode, TeamMemoryAuthor};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::team::Team;
use crate::team::delegate::Caller;
use crate::team::tools::args::{NoArguments, parse};

/// `memory_write` calls a team takes in a minute.
const WRITES_PER_MINUTE: usize = 10;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteArguments {
    text: String,
    revision: u32,
    #[serde(default)]
    mode: Mode,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Replace,
    Append,
}

pub(super) async fn read(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let NoArguments {} = parse(arguments)?;
    caller.admitted(team).await?;
    let memory = crate::teams::data::memory(&team.store, team_of(caller))
        .await
        .map_err(|_| "Claude Manager could not read the team memory".to_owned())?;
    Ok(shown(&memory))
}

pub(super) async fn write(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let WriteArguments {
        text,
        revision,
        mode,
    } = parse(arguments)?;
    caller.admitted(team).await?;
    let id = team_of(caller);
    let is_admitted = team
        .roles
        .memory_writes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .admit(
            id.to_owned(),
            tokio::time::Instant::now(),
            WRITES_PER_MINUTE,
        );
    if !is_admitted {
        return Err(format!(
            "the team memory was written {WRITES_PER_MINUTE} times in the last minute; gather \
             what to keep and write it once"
        ));
    }
    let text = match mode {
        Mode::Replace => text,
        Mode::Append => {
            // Said of the lines it gives, not of where they land.
            if let Some(line) = crate::teams::secrets::secret_line(&text) {
                return Err(format!(
                    "line {line} of text looks like a key, token or password; team memory \
                     never keeps secrets"
                ));
            }
            let memory = crate::teams::data::memory(&team.store, id)
                .await
                .map_err(|_| "Claude Manager could not read the team memory".to_owned())?;
            if memory.revision != revision {
                return Err(CONFLICT.to_owned());
            }
            appended(&memory.text, &text)
        }
    };
    let memory = crate::teams::data::write_memory(
        &team.store,
        &team.events,
        id,
        text,
        revision,
        TeamMemoryAuthor::Lead,
    )
    .await
    .map_err(|error| match error.code {
        ErrorCode::Conflict => CONFLICT.to_owned(),
        // Too long, not text, or a line that looks like a secret: it says which.
        ErrorCode::InvalidRequest => error.message,
        _ => "Claude Manager could not keep the team memory".to_owned(),
    })?;
    Ok(shown(&memory))
}

fn team_of(caller: &Caller) -> &str {
    caller.team().unwrap_or_default()
}

fn shown(memory: &cm_proto::TeamMemory) -> Value {
    let mut shown = json!({"text": memory.text, "revision": memory.revision});
    if let Some(at) = memory.updated_at {
        shown["updatedAt"] = json!(at);
    }
    if let Some(by) = memory.updated_by {
        shown["updatedBy"] = json!(match by {
            TeamMemoryAuthor::User => "user",
            TeamMemoryAuthor::Lead => "lead",
        });
    }
    shown
}

const CONFLICT: &str = "the team memory changed since you read it (the user or another \
    goal's lead wrote it); read it again with memory_read and write your change on top of what \
    it says now";

/// `addition` after `text`, on a line of its own.
fn appended(text: &str, addition: &str) -> String {
    let (text, addition) = (text.trim_end(), addition.trim_end());
    if text.is_empty() {
        return addition.to_owned();
    }
    format!("{text}\n{addition}")
}

#[cfg(test)]
mod tests {
    use super::appended;

    #[test]
    fn an_addition_goes_on_its_own_line() {
        assert_eq!(appended("", "- one"), "- one");
        assert_eq!(appended("- one\n\n", "- two\n"), "- one\n- two");
    }
}
