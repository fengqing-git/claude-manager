//! How large a conversation's record is, what Claude Code summarized last in it, and whether it
//! ends with Claude Code going on in another: read from the library on this computer where the
//! account's records are there, else asked of its running Linux (`record_size.py`). Claude Code
//! reads the whole record as it takes a conversation up again, so one grown far too large keeps
//! it from getting ready in time (`docs/crew.md`).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::chat::is_session_id;
use serde::Deserialize;
use serde_json::Value;

use super::owners::has_record;
use super::record_lookup;
use crate::daemon::Daemon;

/// From this size on the person is told.
pub(crate) const WARN_BYTES: u64 = 500_000_000;
/// From this size on a conversation is not taken up again: a new one goes on from it.
pub(crate) const LIMIT_BYTES: u64 = 1_000_000_000;
/// The most of a summary that goes into the new conversation.
const MAX_SUMMARY_BYTES: usize = 32 * 1024;
/// How far back from its end a record is looked through for the last summary.
const REACH: u64 = 512 * 1024 * 1024;
/// And for its last message: only the CLI's own short rows come after it.
const END_REACH: u64 = 1024 * 1024;
/// A longer line is no summary.
const MAX_LINE: u64 = 4 * 1024 * 1024;
const CHUNK: u64 = 1024 * 1024;
/// Quotes inside a message's text come escaped and never match.
const MARK: &[u8] = br#""isCompactSummary":true"#;
const PROBE: &str = include_str!("record_size.py");
const PROBE_TIME: Duration = Duration::from_secs(30);
/// While someone waits for the answer to go on.
const SOON: Duration = Duration::from_secs(10);

/// The size of `account`'s record of `session`; `None` when it can't be read now, as when it is
/// only in its Linux, which does not run.
pub(crate) async fn size(daemon: &Daemon, account: InstanceId, session: &str) -> Option<u64> {
    if !is_session_id(session) {
        return None;
    }
    if let Some(path) = here(daemon, account, session).await {
        return tokio::task::spawn_blocking(move || std::fs::symlink_metadata(path))
            .await
            .ok()?
            .ok()
            .map(|metadata| metadata.len());
    }
    let output = probe(daemon, account, session, "size", 4096).await?;
    read_probe(&output).map(|(bytes, _)| bytes)
}

/// The size of the record of `session` that `account`'s Claude Code finds in its Linux now, zero
/// when it finds none; `None` when that Linux does not say.
pub(crate) async fn in_linux(daemon: &Daemon, account: InstanceId, session: &str) -> Option<u64> {
    if !is_session_id(session) {
        return None;
    }
    let asked = probe(daemon, account, session, "size", 4096);
    let output = tokio::time::timeout(SOON, asked).await.ok()??;
    if output.trim_ascii().is_empty() {
        return Some(0);
    }
    read_probe(&output).map(|(bytes, _)| bytes)
}

/// What Claude Code summarized last in `account`'s record of `session`, when it can be read now.
pub(crate) async fn last_summary(
    daemon: &Daemon,
    account: InstanceId,
    session: &str,
) -> Option<String> {
    if !is_session_id(session) {
        return None;
    }
    if let Some(path) = here(daemon, account, session).await {
        return tokio::task::spawn_blocking(move || {
            let mut file = cm_platform::open_without_links(&path)?;
            let len = file.metadata()?.len();
            last_in(&mut file, len)
        })
        .await
        .ok()?
        .ok()
        .flatten();
    }
    let limit = usize::try_from(MAX_LINE).unwrap_or(usize::MAX) + 4096;
    let output = probe(daemon, account, session, "summary", limit).await?;
    summary_of(read_probe(&output)?.1?)
}

/// Whether `account`'s record of `session` ends with Claude Code going on in another session by
/// itself, as when its list of sessions moves one to the background; `None` when there is no
/// record, or it can't be read now.
pub(crate) async fn is_moved_on(
    daemon: &Daemon,
    account: InstanceId,
    session: &str,
) -> Option<bool> {
    if !is_session_id(session) {
        return None;
    }
    if let Some(path) = here(daemon, account, session).await {
        let end = tokio::task::spawn_blocking(move || {
            let mut file = cm_platform::open_without_links(&path)?;
            let len = file.metadata()?.len();
            let start = len.saturating_sub(END_REACH);
            read_at(&mut file, start, len - start)
        })
        .await
        .ok()?
        .ok()?;
        return Some(ends_moved_on(&end));
    }
    let output = probe(daemon, account, session, "end", 4096).await?;
    Some(read_probe(&output)?.1.is_some_and(ends_moved_on))
}

/// The record's file on this computer, where the account's records are read here.
async fn here(daemon: &Daemon, account: InstanceId, session: &str) -> Option<PathBuf> {
    let (list, _, is_here) = record_lookup::here(daemon, account).await.ok()?;
    if !is_here {
        return None;
    }
    let session = session.to_owned();
    tokio::task::spawn_blocking(move || {
        let name = format!("{session}.jsonl");
        list.folders
            .iter()
            .filter(|folder| has_record(folder, &session))
            .map(|folder| folder.join(&name))
            .max_by_key(|path| std::fs::metadata(path).map_or(0, |metadata| metadata.len()))
    })
    .await
    .ok()
    .flatten()
}

/// Asks the account's Linux, while it runs.
async fn probe(
    daemon: &Daemon,
    account: InstanceId,
    session: &str,
    what: &str,
    limit: usize,
) -> Option<Vec<u8>> {
    let handle = daemon.instances.get(account)?;
    let linux = handle.account()?.clone();
    let argv = probe_argv(session, what);
    linux
        .service_output(argv, limit, PROBE_TIME)
        .await
        .inspect_err(|error| {
            tracing::debug!(instance = %account, %error, "could not ask Linux about a record");
        })
        .ok()
}

fn probe_argv(session: &str, what: &str) -> Vec<String> {
    let mut argv: Vec<String> = ["python3", "-I", "-c", PROBE, session, what]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let reach = if what == "end" { END_REACH } else { REACH };
    argv.extend([reach.to_string(), MAX_LINE.to_string()]);
    argv
}

/// The probe's size, and the line after it.
fn read_probe(output: &[u8]) -> Option<(u64, Option<&[u8]>)> {
    #[derive(Deserialize)]
    struct Size {
        bytes: u64,
    }
    let mut lines = output.split(|byte| *byte == b'\n');
    let size: Size = serde_json::from_slice(lines.next()?).ok()?;
    Some((size.bytes, lines.next().filter(|line| !line.is_empty())))
}

/// Whether the last of a record's lines that is a message or says where it went on says that.
fn ends_moved_on(end: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Line {
        #[serde(rename = "type")]
        kind: String,
    }
    end.split(|byte| *byte == b'\n')
        .rev()
        .filter_map(|line| serde_json::from_slice::<Line>(line).ok())
        .find(|line| matches!(line.kind.as_str(), "user" | "assistant" | "continued-in"))
        .is_some_and(|line| line.kind == "continued-in")
}

/// The words of a compaction summary's record.
fn summary_of(line: &[u8]) -> Option<String> {
    let record: Value = serde_json::from_slice(line).ok()?;
    if record["type"] != "user" || record["isCompactSummary"] != Value::Bool(true) {
        return None;
    }
    let text = match &record["message"]["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| bounded(text))
}

/// A summary too long keeps its start and, mostly, its end, which says what goes on now.
fn bounded(text: &str) -> String {
    if text.len() <= MAX_SUMMARY_BYTES {
        return text.to_owned();
    }
    let head = text.floor_char_boundary(MAX_SUMMARY_BYTES / 4);
    let tail = text.ceil_char_boundary(text.len() - MAX_SUMMARY_BYTES * 3 / 4);
    format!("{}\n[…]\n{}", &text[..head], &text[tail..])
}

/// The last compaction summary of `file`, looking back from its end.
fn last_in(file: &mut File, len: u64) -> io::Result<Option<String>> {
    let floor = len.saturating_sub(REACH);
    let mut end = len;
    while end > floor {
        let start = end.saturating_sub(CHUNK).max(floor);
        // With a little of what follows, for a mark across the two.
        let reach = (end + MARK.len() as u64 - 1).min(len);
        let chunk = read_at(file, start, reach - start)?;
        let mut search = chunk.len();
        while let Some(at) = rfind(&chunk[..search]) {
            let line = line_around(file, start + at as u64, len)?;
            if let Some(summary) = line.as_deref().and_then(summary_of) {
                return Ok(Some(summary));
            }
            search = at + MARK.len() - 1;
        }
        end = start;
    }
    Ok(None)
}

fn rfind(haystack: &[u8]) -> Option<usize> {
    // The `C` is rare in a record: checked first, most places cost one comparison.
    haystack
        .windows(MARK.len())
        .rposition(|window| window[3] == MARK[3] && window == MARK)
}

fn read_at(file: &mut File, start: u64, length: u64) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; usize::try_from(length).map_err(io::Error::other)?];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The whole line `at` is in, unless it is too long to be a summary.
fn line_around(file: &mut File, at: u64, len: u64) -> io::Result<Option<Vec<u8>>> {
    let low = at.saturating_sub(MAX_LINE);
    let before = read_at(file, low, at - low)?;
    let start = match before.iter().rposition(|byte| *byte == b'\n') {
        Some(newline) => low + newline as u64 + 1,
        None if low == 0 => 0,
        None => return Ok(None),
    };
    let high = at.saturating_add(MAX_LINE).min(len);
    let after = read_at(file, at, high - at)?;
    let end = match after.iter().position(|byte| *byte == b'\n') {
        Some(newline) => at + newline as u64,
        None if high == len => len,
        None => return Ok(None),
    };
    read_at(file, start, end - start).map(Some)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use serde_json::json;

    use super::*;

    const SESSION: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";

    fn summary_line(content: Value) -> String {
        json!({"type": "user", "isCompactSummary": true, "message": {"role": "user", "content": content}})
            .to_string()
    }

    /// A message that only quotes the mark is no summary.
    fn quoting_line() -> String {
        let text = r#"the record says "isCompactSummary":true"#;
        json!({"type": "user", "message": {"role": "user", "content": text}}).to_string()
    }

    fn last_of(content: &[u8]) -> Option<String> {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(content).unwrap();
        last_in(&mut file, content.len() as u64).unwrap()
    }

    #[test]
    fn the_last_summary_is_found_from_the_end_also_across_chunks() {
        assert_eq!(last_of(b""), None);
        assert_eq!(last_of(quoting_line().as_bytes()), None);
        let first = summary_line(json!("first"));
        let last = summary_line(json!([{"type": "text", "text": " the last "}]));
        let mark = last.find(r#""isCompactSummary""#).unwrap();
        // The last one's mark begins just before the last chunk does.
        let after = CHUNK as usize + 5 - (last.len() - mark) - 1;
        let tail = format!(
            "{}\n{}",
            "x".repeat(after - 1 - quoting_line().len()),
            quoting_line()
        );
        let content = format!("{first}\n{last}\n{tail}");
        assert_eq!(
            content.len() - content.rfind(&last).unwrap() - mark,
            CHUNK as usize + 5
        );
        assert_eq!(last_of(content.as_bytes()).as_deref(), Some("the last"));
        let content = format!("{first}\n{}\n", quoting_line());
        assert_eq!(last_of(content.as_bytes()).as_deref(), Some("first"));
    }

    /// A record Claude Code moved on from, and one that went on after that.
    fn left_and_taken_up() -> [String; 2] {
        let said = json!({"type": "user", "message": {"role": "user", "content": "hi"}});
        let moved =
            json!({"type": "continued-in", "sessionId": SESSION, "continuedInSessionId": SESSION});
        let after = json!({"type": "last-prompt", "lastPrompt": "\"type\":\"user\""});
        let left = format!("{said}\n{moved}\n{after}\n");
        let taken_up = format!("{left}{said}\n{after}\n");
        [left, taken_up]
    }

    #[test]
    fn a_record_ends_with_claude_code_going_on_elsewhere() {
        let [left, taken_up] = left_and_taken_up();
        assert!(ends_moved_on(left.as_bytes()));
        // Read from amid its first line on.
        assert!(ends_moved_on(&left.as_bytes()[9..]));
        assert!(!ends_moved_on(taken_up.as_bytes()));
        assert!(!ends_moved_on(b"") && !ends_moved_on(b"{\"type\":7}\nx"));
    }

    #[test]
    fn a_long_summary_keeps_its_start_and_its_end() {
        let text = format!("start{}end", "記".repeat(MAX_SUMMARY_BYTES));
        let kept = summary_of(summary_line(json!(text)).as_bytes()).unwrap();
        assert!(
            kept.starts_with("start") && kept.ends_with("end"),
            "{}",
            kept.len()
        );
        assert!(kept.contains("\n[…]\n") && kept.len() <= MAX_SUMMARY_BYTES + 8);
    }

    #[cfg(unix)]
    #[test]
    fn linux_is_asked_the_same() {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join(".claude/projects/-work");
        std::fs::create_dir_all(&project).unwrap();
        let ask = |what: &str| {
            let argv = probe_argv(SESSION, what);
            let mut command = std::process::Command::new(&argv[0]);
            command.args(&argv[1..]).env("HOME", home.path());
            cm_platform::std_child_output(&mut command).unwrap().stdout
        };
        assert_eq!(read_probe(&ask("size")), None, "no record yet");
        let content = format!(
            "{}\n{}\n{}\n",
            summary_line(json!("older")),
            summary_line(json!("newer")),
            quoting_line()
        );
        std::fs::write(project.join(format!("{SESSION}.jsonl")), &content).unwrap();
        assert_eq!(read_probe(&ask("size")), Some((content.len() as u64, None)));
        let output = ask("summary");
        let (bytes, line) = read_probe(&output).unwrap();
        assert_eq!(bytes, content.len() as u64);
        assert_eq!(line.and_then(summary_of).as_deref(), Some("newer"));
        for (content, is_left) in left_and_taken_up().into_iter().zip([true, false]) {
            std::fs::write(project.join(format!("{SESSION}.jsonl")), &content).unwrap();
            let output = ask("end");
            let (bytes, line) = read_probe(&output).unwrap();
            assert_eq!(bytes, content.len() as u64);
            assert_eq!(line.is_some_and(ends_moved_on), is_left);
        }
    }
}
