//! What agy has of the conversations that the app does not have open itself (`conversations.py`):
//! which there are, what was said in one, who has one open, and deleting one. The program begins
//! with two files of the relay's (`apps/desktop/guest/agy`), so that a key is hidden here as it is
//! there.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use cm_guest::{ExitStatus, RunOpts};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::AgyError;
use super::ready::while_running;
use crate::error::{InstanceError, Result, excerpt};
use crate::runtime::Inner;

const SOURCE: &str = concat!(
    include_str!("../../../../apps/desktop/guest/agy/wire.py"),
    "\n",
    include_str!("../../../../apps/desktop/guest/agy/masks.py"),
    "\n",
    include_str!("conversations.py"),
);
/// A little more than the program tells of one conversation.
const MAX_OUTPUT: usize = 64 * 1024 * 1024;
/// What the program has less than whoever waits for it, so that it ends agy itself.
const MARGIN: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_secs(60);
const READ: Duration = Duration::from_secs(120);
const ASK: Duration = Duration::from_secs(20);
const CLEAN: Duration = Duration::from_secs(90);

/// A conversation as agy lists it: none that nobody ever spoke in, and no subagent's.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyListed {
    pub conversation: String,
    pub cwd: String,
    pub title: Option<String>,
    /// As agy writes times, as the next one.
    pub updated_at: Option<String>,
    /// Where agy's own record of it could be read, as what was said first.
    pub created_at: Option<String>,
    pub words: Option<String>,
    /// Another one once anybody said something in it.
    pub stamp: String,
}

/// All of them, as they were when it had this `mark`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyListing {
    pub mark: String,
    /// `None` where nothing changed since the mark that was asked with.
    pub found: Option<AgyFound>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgyFound {
    pub listed: Vec<AgyListed>,
    /// Every one there is, also those that agy does not list.
    pub there: Vec<String>,
}

/// A step of a conversation, by agy's own count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyStep {
    pub number: u64,
    pub at: String,
    /// Something the person said.
    pub is_persons: bool,
}

/// How much of a conversation's past somebody has already.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgyPastKnown<'a> {
    /// All there was when it had this stamp.
    pub stamp: Option<&'a str>,
    /// It was too long when it had this stamp.
    pub too_long: Option<&'a str>,
}

/// What was said in a conversation.
#[derive(Clone, PartialEq, Eq)]
pub enum AgyPastRead {
    /// Nothing but what is known.
    Same,
    Told {
        told: AgyTold,
        /// Where agy's own record could not be read there are none.
        steps: Vec<AgyStep>,
        stamp: String,
    },
    /// agy has no such conversation.
    Missing,
    /// Too much of it to be read at once, and so it stays until it has another stamp.
    TooLong { stamp: String },
}

/// What `agy acp` says of a conversation's past, message by message.
#[derive(Clone, PartialEq, Eq)]
pub struct AgyTold(Bytes);

impl AgyTold {
    /// The `params` of each `session/update`, in order.
    pub fn updates(&self) -> impl Iterator<Item = Value> {
        lines(&self.0).filter_map(|line| {
            let mut line: Value = serde_json::from_slice(line).ok()?;
            let is_update = line["method"] == "session/update";
            is_update.then(|| line["params"].take())
        })
    }

    /// Of these messages, as a simulated account tells them.
    pub fn of(updates: impl IntoIterator<Item = Value>) -> Self {
        let lines = updates.into_iter().map(|params| {
            format!(
                "{}\n",
                json!({ "method": "session/update", "params": params })
            )
        });
        Self(lines.collect::<String>().into())
    }
}

/// Who has a conversation open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgyOpen {
    /// agy in a terminal, which locks it.
    pub in_terminal: bool,
    /// Another program, as `agy acp`, which locks nothing. It lets go of the file once it was idle
    /// for half a minute, and goes on with the conversation nonetheless: from then on nobody can
    /// tell that it has it.
    pub elsewhere: bool,
}

/// Where a copy ends that is made of the beginning of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgyForkUntil {
    /// The last step it needs: the turn that this is of goes along to its end.
    pub step: u64,
    /// When that was there already, in seconds since 1970 by this computer's clock.
    pub by: Option<i64>,
}

/// What became of one that was to have a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyForked {
    /// This one, which nobody has open.
    Made(String),
    /// agy in a terminal has the one it was to be made from.
    InTerminal,
    /// agy has no such conversation.
    Missing,
    /// It has another step of that number by now: somebody took back what was there.
    Changed,
}

/// What became of one that was to be deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgyCleaned {
    Gone {
        was_there: bool,
    },
    /// Somebody has it open: nothing was touched.
    Open(AgyOpen),
    /// agy left it where it was, which it gives no reason for: nothing was touched.
    Kept,
}

/// All of these are what somebody wrote: not for a log.
macro_rules! nothing_said {
    ($($name:ident),*) => {
        $(impl std::fmt::Debug for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        })*
    };
}
nothing_said!(AgyListed, AgyPastRead, AgyTold);

pub(super) async fn look(inner: &Inner, mark: Option<&str>) -> Result<AgyListing> {
    let answer = ask(inner, "look", json!({ "mark": mark }), LOOK).await?;
    answer.fine()?;
    listing(&answer.output).ok_or_else(|| answer.broken())
}

pub(super) async fn past(
    inner: &Inner,
    conversation: &str,
    known: AgyPastKnown<'_>,
) -> Result<AgyPastRead> {
    let AgyPastKnown { stamp, too_long } = known;
    let given = json!({
        "conversation": conversation,
        "stamp": stamp,
        "tooLong": too_long,
    });
    let answer = ask(inner, "past", given, READ).await?;
    match &answer.problem {
        Some(Problem { problem, .. }) if problem == "missing" => return Ok(AgyPastRead::Missing),
        Some(Problem { problem, why }) if problem == "tooLong" => {
            return Ok(AgyPastRead::TooLong { stamp: why.clone() });
        }
        _ => answer.fine()?,
    }
    read(&answer.output).ok_or_else(|| answer.broken())
}

pub(super) async fn open(inner: &Inner, conversation: &str) -> Result<AgyOpen> {
    let given = json!({ "conversation": conversation });
    let answer = ask(inner, "open", given, ASK).await?;
    answer.fine()?;
    let open: Open = find(&answer.output).ok_or_else(|| answer.broken())?;
    Ok(AgyOpen {
        in_terminal: open.in_terminal,
        elsewhere: open.elsewhere,
    })
}

pub(super) async fn fork(
    inner: &Inner,
    conversation: &str,
    cwd: &str,
    until: Option<AgyForkUntil>,
) -> Result<AgyForked> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let given = json!({
        "conversation": conversation,
        "cwd": cwd,
        "step": until.map(|until| until.step),
        "by": until.and_then(|until| until.by),
        "now": now.unwrap_or_default().as_secs(),
    });
    let answer = ask(inner, "fork", given, LOOK).await?;
    match answer.problem.as_ref().map(|problem| &*problem.problem) {
        Some("missing") => return Ok(AgyForked::Missing),
        Some("inTerminal") => return Ok(AgyForked::InTerminal),
        Some("changed") => return Ok(AgyForked::Changed),
        _ => answer.fine()?,
    }
    let made: Forked = find(&answer.output).ok_or_else(|| answer.broken())?;
    Ok(AgyForked::Made(made.fork))
}

pub(super) async fn clean(inner: &Inner, conversation: &str) -> Result<AgyCleaned> {
    let given = json!({ "conversation": conversation });
    let answer = ask(inner, "clean", given, CLEAN).await?;
    let open = match answer.problem.as_ref().map(|problem| &*problem.problem) {
        Some("inTerminal") => AgyOpen {
            in_terminal: true,
            elsewhere: false,
        },
        Some("open") => AgyOpen {
            in_terminal: false,
            elsewhere: true,
        },
        Some("kept") => return Ok(AgyCleaned::Kept),
        _ => {
            answer.fine()?;
            let cleaned: Cleaned = find(&answer.output).ok_or_else(|| answer.broken())?;
            return Ok(AgyCleaned::Gone {
                was_there: cleaned.was_there,
            });
        }
    };
    Ok(AgyCleaned::Open(open))
}

struct Answer {
    word: &'static str,
    output: Bytes,
    problem: Option<Problem>,
}

#[derive(Deserialize)]
struct Problem {
    problem: String,
    #[serde(default)]
    why: String,
}

impl Answer {
    fn fine(&self) -> Result<()> {
        match &self.problem {
            Some(Problem { problem, why }) => Err(refused(self.word, &format!("{problem}: {why}"))),
            None => Ok(()),
        }
    }

    fn broken(&self) -> InstanceError {
        refused(self.word, "an answer nobody can read")
    }
}

/// Whoever was asked is there, and said no.
fn refused(word: &str, why: &str) -> InstanceError {
    AgyError::Conversations(format!("{word}: {why}")).into()
}

/// Nobody answered.
fn failed(word: &str, why: &str) -> InstanceError {
    InstanceError::GuestCommand {
        action: "asking about agy's conversations",
        detail: format!("{word}: {why}"),
    }
}

async fn ask(inner: &Inner, word: &'static str, given: Value, limit: Duration) -> Result<Answer> {
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let options = RunOpts {
        timeout: limit + MARGIN,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    };
    let script = super::script("conversations", &[], &command(word));
    let input = Bytes::from(with_time(given, limit).to_string());
    let work = async {
        Ok(client
            .run_with_input_ended_on_drop(&script, input, options)
            .await?)
    };
    let output = while_running(inner, &machine, work).await?;
    if output.truncated || output.status != ExitStatus::Code(0) {
        // What it says of itself has the names of its files and none of the person's words.
        let why = excerpt(&output.stderr_text());
        let has_ended = matches!(output.status, ExitStatus::Code(_));
        return Err(if has_ended {
            refused(word, &why)
        } else {
            failed(word, &why)
        });
    }
    let problem = find(&output.stdout);
    if problem.is_none() && find::<Done>(&output.stdout).is_none() {
        return Err(failed(word, "an answer that was cut short"));
    }
    Ok(Answer {
        word,
        output: output.stdout.into(),
        problem,
    })
}

fn with_time(mut given: Value, limit: Duration) -> Value {
    given["seconds"] = limit.as_secs().into();
    given
}

pub(super) fn command(word: &str) -> String {
    format!("exec python3 -I -c {} {word}\n", cm_guest::quote(SOURCE))
}

fn lines(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output.split(|byte| *byte == b'\n')
}

/// The last line that is one of these.
fn find<T: DeserializeOwned>(output: &[u8]) -> Option<T> {
    // Nothing but what it says at its end is short, and nothing else is looked for.
    let last = output.rsplit(|byte| *byte == b'\n').take(4);
    last.into_iter()
        .find_map(|line| serde_json::from_slice(line).ok())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Done {
    #[allow(dead_code, reason = "that it is there is what counts")]
    is_done: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Open {
    in_terminal: bool,
    elsewhere: bool,
}

#[derive(Deserialize)]
struct Forked {
    fork: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cleaned {
    was_there: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mark {
    mark: String,
    #[serde(default)]
    is_same: bool,
    /// Not left out: those that are not in it are forgotten.
    there: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct End {
    stamp: String,
    #[serde(default)]
    is_same: bool,
    #[serde(default)]
    steps: Vec<(u64, String, bool)>,
}

pub(super) fn listing(output: &[u8]) -> Option<AgyListing> {
    let Mark {
        mark,
        is_same,
        there,
    } = find(output)?;
    if is_same {
        return Some(AgyListing { mark, found: None });
    }
    let there = there?;
    let listed = lines(output).filter_map(|line| serde_json::from_slice(line).ok());
    let listed = listed.collect();
    Some(AgyListing {
        mark,
        found: Some(AgyFound { listed, there }),
    })
}

pub(super) fn read(output: &Bytes) -> Option<AgyPastRead> {
    let End {
        stamp,
        is_same,
        steps,
    } = find(output)?;
    if is_same {
        return Some(AgyPastRead::Same);
    }
    let step = |(number, at, is_persons)| AgyStep {
        number,
        at,
        is_persons,
    };
    Some(AgyPastRead::Told {
        told: AgyTold(output.clone()),
        steps: steps.into_iter().map(step).collect(),
        stamp,
    })
}

#[cfg(test)]
mod tests {

    use super::*;

    const ONE: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    #[test]
    fn reads_what_the_program_lists() {
        let row = json!({
            "conversation": ONE, "cwd": "/Users/me/app", "title": null, "updatedAt": "2026-12-31T07:14:25Z",
            "createdAt": null, "words": "Fix it", "stamp": "1.2/",
        });
        // One without a folder is none that could be shown anywhere.
        let strange = json!({ "conversation": ONE, "cwd": null, "stamp": "1.2/" });
        let end = json!({ "mark": "m1", "there": [ONE, "another"] });
        let output = format!("{row}\n{strange}\n{end}\n{{\"isDone\": true}}\n");
        let listing = listing(output.as_bytes()).unwrap();
        assert_eq!(listing.mark, "m1");
        let AgyFound { listed, there } = listing.found.unwrap();
        assert_eq!((listed.len(), there.len()), (1, 2));
        assert_eq!(listed[0].words.as_deref(), Some("Fix it"));
        assert_eq!((&listed[0].title, &listed[0].created_at), (&None, &None));
        let of = |output: &[u8]| super::listing(output).unwrap().found;
        let same = b"{\"mark\": \"m1\", \"isSame\": true}\n{\"isDone\": true}\n";
        assert_eq!(of(same), None);
        let none = b"{\"mark\": \"m0\", \"there\": []}\n{\"isDone\": true}\n";
        assert_eq!(of(none), Some(AgyFound::default()));
        // Nobody said which there are, and that is not to say that there are none.
        let cut = b"{\"mark\": \"m0\"}\n{\"isDone\": true}\n";
        assert_eq!(super::listing(cut), None);
    }

    #[test]
    fn reads_what_was_said_with_its_steps() {
        let said = json!({ "sessionId": ONE, "update": { "sessionUpdate": "user_message_chunk" } });
        let update = json!({ "jsonrpc": "2.0", "method": "session/update", "params": said });
        let end = json!({ "steps": [[0, "2026-12-31T07:14:25Z", true]], "stamp": "3.4/" });
        let output = format!("{update}\n{end}\n{{\"isDone\": true}}\n").into();
        let Some(AgyPastRead::Told { told, steps, stamp }) = read(&output) else {
            panic!("it was told");
        };
        assert_eq!(told.updates().collect::<Vec<_>>(), [said]);
        assert_eq!(
            (steps.len(), steps[0].is_persons, &*stamp),
            (1, true, "3.4/")
        );
        let same =
            Bytes::from_static(b"{\"stamp\": \"3.4/\", \"isSame\": true}\n{\"isDone\": true}\n");
        assert_eq!(read(&same), Some(AgyPastRead::Same));
        assert_eq!(read(&Bytes::from_static(b"{\"isDone\": true}\n")), None);
    }

    #[test]
    fn nothing_that_was_said_is_for_a_log() {
        let told = AgyTold(Bytes::from_static(b"hunter2"));
        let shown = format!("{told:?} {:?}", AgyPastRead::Missing);
        assert_eq!(shown, "AgyTold { .. } AgyPastRead { .. }");
    }
}
