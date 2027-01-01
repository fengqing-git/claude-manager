//! The person's own settings of agy: whether agy can read them, and changes of the few that the
//! app has to see to. All of it is in `settings.py`, which our launcher asks as well.

use std::time::Duration;

use cm_guest::{ExitStatus, GuestClient, Output, RunOpts};
use serde_json::{Map, Value, json};

use super::{AgyError, files};
use crate::error::{InstanceError, Result, excerpt};

const TIMEOUT: Duration = Duration::from_secs(30);
/// How it ends when agy cannot read them, as our launcher and `key.sh` do then.
const UNREADABLE: ExitStatus = ExitStatus::Code(78);

/// `Err(AgyError::Settings)` when agy cannot read them, or goes by none of the person's rules for
/// one that is written wrong.
pub(super) async fn check(client: &GuestClient) -> Result<()> {
    run(client, "check", &Value::Null).await
}

/// These keys get these values, and those with null go. `Err(AgyError::Settings)` when agy cannot
/// read what is there, and nothing was changed then.
pub(super) async fn change(client: &GuestClient, changes: &Map<String, Value>) -> Result<()> {
    run(client, "change", &json!(changes)).await
}

async fn run(client: &GuestClient, word: &str, input: &Value) -> Result<()> {
    let options = RunOpts {
        timeout: TIMEOUT,
        ..RunOpts::default()
    };
    let script = super::script(
        "settings",
        &[],
        &format!("exec {} {word}\n", files::SETTINGS),
    );
    let input = input.to_string().into();
    let output = client.run_with_input(&script, input, options).await?;
    outcome("looking at agy's settings", &output)
}

/// What came of a script that ends as `agy-settings` does.
pub(super) fn outcome(action: &'static str, output: &Output) -> Result<()> {
    if output.status.is_success() {
        return Ok(());
    }
    let said = output.stderr_text();
    let last = said.lines().next_back().unwrap_or_default();
    if output.status == UNREADABLE
        && let Some((path, problem)) = last
            .strip_prefix("agy cannot read ")
            .and_then(|rest| rest.split_once(": "))
    {
        return Err(AgyError::Settings {
            path: path.to_owned(),
            problem: problem.to_owned(),
        }
        .into());
    }
    Err(InstanceError::GuestCommand {
        action,
        detail: format!("{:?}: {}", output.status, excerpt(&said)),
    })
}
