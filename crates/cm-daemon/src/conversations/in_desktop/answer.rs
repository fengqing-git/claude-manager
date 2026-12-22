//! What Claude Desktop made of a conversation it was handed. It tells the person in its own
//! window alone; its log says the same in words that carry nothing of the conversation, and the
//! Claude Code it starts for one it took registers like any other. Whichever tells first counts.

use std::time::Duration;

use cm_proto::DesktopAnswer;
use serde::{Deserialize, Deserializer};

use crate::runtime::Account;

const READER: &str = include_str!("answer.py");
const MARK_TIME: Duration = Duration::from_secs(10);
/// Claude Desktop may wait ten seconds for its page and five more for a conversation at work.
const ANSWER_LIMIT: Duration = Duration::from_secs(40);
const LOOK_EVERY: Duration = Duration::from_secs(2);
const MAX_OUTPUT: usize = 16 * 1024;
const MAX_NAME: usize = 40;

/// What the reader found.
#[derive(Deserialize)]
struct Found {
    outcome: String,
    #[serde(default, deserialize_with = "name")]
    category: Option<String>,
    #[serde(default, deserialize_with = "name")]
    error: Option<String>,
}

/// A short name, or `unknown` for anything that does not look like one: it comes out of Linux,
/// and goes into the log.
fn name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.map(|text| {
        let is_name = (1..=MAX_NAME).contains(&text.len())
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        if is_name { text } else { "unknown".to_owned() }
    }))
}

/// Where Claude Desktop's logs end now; none when Linux could not say.
pub(super) async fn mark(account: &Account) -> Option<String> {
    let output = account
        .service_output(argv(&["mark"]), MAX_OUTPUT, MARK_TIME)
        .await
        .inspect_err(|error| tracing::debug!(%error, "could not look at Claude Desktop's log"))
        .ok()?;
    let mark = String::from_utf8(output).ok()?.trim().to_owned();
    (!mark.is_empty()).then_some(mark)
}

/// How it went with `session`, handed over after `mark`.
pub(super) async fn after(account: &Account, session: &str, mark: Option<String>) -> DesktopAnswer {
    first(said(account, session, mark), taken_up(account, session)).await
}

async fn first(
    said: impl Future<Output = Option<DesktopAnswer>>,
    taken_up: impl Future<Output = ()>,
) -> DesktopAnswer {
    let said = async {
        match said.await {
            Some(answer) => answer,
            // Its log tells nothing: only its Claude Code still can.
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        biased;
        answer = said => answer,
        () = taken_up => DesktopAnswer::Opened,
        () = tokio::time::sleep(ANSWER_LIMIT) => DesktopAnswer::Silent,
    }
}

async fn said(account: &Account, session: &str, mark: Option<String>) -> Option<DesktopAnswer> {
    let mark = mark?;
    let seconds = ANSWER_LIMIT.as_secs().to_string();
    let output = account
        .service_output(
            argv(&["wait", session, &mark, &seconds]),
            MAX_OUTPUT,
            ANSWER_LIMIT + MARK_TIME,
        )
        .await
        .inspect_err(|error| tracing::debug!(%error, "could not read Claude Desktop's log"))
        .ok()?;
    parse(&output)
}

/// Resolves once Claude Desktop runs `session`'s Claude Code.
async fn taken_up(account: &Account, session: &str) {
    tokio::time::sleep(LOOK_EVERY).await;
    registered(account, session).await;
}

/// Resolves once Claude Desktop's own Claude Code says in Linux that it has `session` open.
pub(super) async fn registered(account: &Account, session: &str) {
    loop {
        let open = account.open_conversations().await;
        if open
            .iter()
            .any(|open| open.desktop && open.session == session)
        {
            return;
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

fn argv(arguments: &[&str]) -> Vec<String> {
    ["python3", "-I", "-c", READER]
        .iter()
        .chain(arguments)
        .map(|word| (*word).to_owned())
        .collect()
}

fn parse(output: &[u8]) -> Option<DesktopAnswer> {
    let found: Found = serde_json::from_slice(output).ok()?;
    let (category, error) = (found.category.as_deref(), found.error.as_deref());
    Some(match found.outcome.as_str() {
        "opened" => DesktopAnswer::Opened,
        "declined" => DesktopAnswer::Declined,
        _ => {
            tracing::info!(
                category = category.unwrap_or("none"),
                error = error.unwrap_or("none"),
                "Claude Desktop did not take a conversation up"
            );
            refused(category, error)
        }
    })
}

/// By the categories Claude Desktop logs (19.39161).
fn refused(category: Option<&str>, error: Option<&str>) -> DesktopAnswer {
    match (category, error) {
        (Some("running"), _) => DesktopAnswer::AtWork,
        (Some("transcript_missing"), _) => DesktopAnswer::NoRecord,
        (Some("auth_expired"), _) => DesktopAnswer::SignInExpired,
        (Some("network"), _) => DesktopAnswer::NotSignedIn,
        // What the conversation's organization or provider keeps from this sign-in.
        (Some("other"), Some("CliResumeRefusedError")) => DesktopAnswer::Refused,
        _ => DesktopAnswer::Failed,
    }
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod tests;
