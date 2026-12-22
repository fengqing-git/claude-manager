use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

use pretty_assertions::assert_eq;

use super::*;

const SESSION: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const OTHER: &str = "1c8d7f3f-9e2b-4d4c-8f60-2b3c4d5e6f70";

/// Linux with Claude Desktop's folder, and its reader run there.
struct Linux {
    home: tempfile::TempDir,
}

impl Linux {
    fn new() -> Self {
        Self {
            home: tempfile::TempDir::new().unwrap(),
        }
    }

    /// `app`: `Claude`, or `Claude-3p` while no Claude account is signed in.
    fn log(&self, app: &str) -> PathBuf {
        self.home
            .path()
            .join(format!(".config/{app}/logs/main.log"))
    }

    fn write(&self, app: &str, lines: &str) {
        let log = self.log(app);
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .unwrap();
        log.write_all(lines.as_bytes()).unwrap();
    }

    fn read(&self, arguments: &[&str]) -> Vec<u8> {
        let argv = argv(arguments);
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]).env("HOME", self.home.path());
        let output = cm_platform::std_child_output(&mut command).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    fn mark(&self) -> String {
        String::from_utf8(self.read(&["mark"])).unwrap()
    }

    /// What it said of [`SESSION`] since `mark`, without waiting for more.
    fn since(&self, mark: &str) -> Option<DesktopAnswer> {
        parse(&self.read(&["wait", SESSION, mark, "0"]))
    }
}

fn failed(session: &str, category: &str, error: &str) -> String {
    format!(
        "2026-01-02 03:04:05 [error] Failed to import CLI session {{ error: '{error}', sessionId: '{session}', category: '{category}' }}\n"
    )
}

#[test]
fn what_claude_desktop_logs_says_how_it_went() {
    use DesktopAnswer::*;
    let error = "Error";
    let refused = "CliResumeRefusedError";
    for (lines, expected) in [
        (
            format!("[info] Imported CLI session {SESSION} as Desktop session local_{SESSION}\n"),
            Opened,
        ),
        (
            format!("[info] CLI session {SESSION} already imported as local_{SESSION}\n"),
            Opened,
        ),
        (
            format!("[info] CLI session {SESSION} already belongs to local_{OTHER}\n"),
            Opened,
        ),
        (failed(SESSION, "running", refused), AtWork),
        (failed(SESSION, "transcript_missing", error), NoRecord),
        (failed(SESSION, "auth_expired", error), SignInExpired),
        (failed(SESSION, "network", error), NotSignedIn),
        (failed(SESSION, "other", refused), Refused),
        (failed(SESSION, "other", error), Failed),
        (failed(SESSION, "page_org_differs", error), Failed),
        (
            "[info] [claude://resume] the take-over was declined, or its box ended\n".into(),
            Declined,
        ),
        (
            "[info] claudeURLHandler: dropping deep link (sign-out under way)\n".into(),
            Failed,
        ),
    ] {
        let linux = Linux::new();
        linux.write(
            "Claude",
            "[info] Resume deep link: importing CLI session x\n",
        );
        let mark = linux.mark();
        assert_eq!(linux.since(&mark), None, "nothing new");
        linux.write("Claude", &lines);
        assert_eq!(linux.since(&mark), Some(expected), "{lines}");
    }
}

#[test]
fn only_what_is_new_and_of_this_conversation_counts() {
    let linux = Linux::new();
    linux.write("Claude", &failed(SESSION, "running", "Error"));
    let mark = linux.mark();
    assert_eq!(linux.since(&mark), None, "said before it was handed over");
    linux.write("Claude", &failed(OTHER, "running", "Error"));
    assert_eq!(linux.since(&mark), None, "another conversation's");
    linux.write(
        "Claude",
        &format!("[info] Imported CLI session {OTHER} as Desktop session local_{SESSION}\n"),
    );
    assert_eq!(linux.since(&mark), None);

    // A long object goes over several lines.
    linux.write(
        "Claude",
        &format!(
            "[error] Failed to import CLI session {{\n  error: 'Error',\n  sessionId: '{SESSION}',\n  category: 'transcript_missing'\n}}\n"
        ),
    );
    assert_eq!(linux.since(&mark), Some(DesktopAnswer::NoRecord));
}

#[test]
fn a_log_that_is_new_or_began_again_is_read_from_its_start() {
    let linux = Linux::new();
    let none = linux.mark();
    assert_eq!(none.trim(), "{}");
    // Signed in without a Claude account it keeps another folder.
    linux.write("Claude-3p", &failed(SESSION, "running", "Error"));
    assert_eq!(linux.since(&none), Some(DesktopAnswer::AtWork));

    let mark = linux.mark();
    let log = linux.log("Claude-3p");
    fs::rename(&log, log.with_extension("old.log")).unwrap();
    linux.write("Claude-3p", &failed(SESSION, "auth_expired", "Error"));
    assert_eq!(linux.since(&mark), Some(DesktopAnswer::SignInExpired));
}

#[test]
fn a_log_that_is_no_file_is_not_waited_for() {
    let linux = Linux::new();
    let pipe = linux.log("Claude");
    fs::create_dir_all(pipe.parent().unwrap()).unwrap();
    nix::unistd::mkfifo(&pipe, nix::sys::stat::Mode::S_IRWXU).unwrap();
    let mark = linux.mark();
    assert_eq!(linux.since(&mark), None);
    linux.write(
        "Claude-3p",
        &format!("2026-01-02 03:04:05 [info] Imported CLI session {SESSION} as local_1\n"),
    );
    assert_eq!(linux.since(&mark), Some(DesktopAnswer::Opened));
}

#[test]
fn an_answer_nobody_knows_is_no_answer() {
    assert_eq!(parse(b""), None);
    assert_eq!(parse(b"Traceback"), None);
    assert_eq!(
        parse(br#"{"outcome":"failed","category":null,"error":null}"#),
        Some(DesktopAnswer::Failed)
    );
}

#[test]
fn only_short_names_of_what_linux_says_reach_the_log() {
    let long = "x".repeat(MAX_NAME + 1);
    for (said, kept) in [
        ("transcript_missing", "transcript_missing"),
        ("CliResumeRefusedError", "CliResumeRefusedError"),
        ("", "unknown"),
        ("two words", "unknown"),
        ("a line\nof its own", "unknown"),
        ("對話", "unknown"),
        (long.as_str(), "unknown"),
    ] {
        let found = serde_json::json!({ "outcome": "failed", "category": said, "error": said });
        let found: Found = serde_json::from_value(found).unwrap();
        assert_eq!(found.category.as_deref(), Some(kept), "{said:?}");
        assert_eq!(found.error.as_deref(), Some(kept), "{said:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn whichever_tells_first_counts() {
    use std::future::{pending, ready};
    let after = |seconds| tokio::time::sleep(Duration::from_secs(seconds));

    let started = tokio::time::Instant::now();
    assert_eq!(
        first(ready(Some(DesktopAnswer::AtWork)), ready(())).await,
        DesktopAnswer::AtWork,
        "its own word before what runs"
    );
    // A log that says nothing leaves it to the Claude Code it starts.
    assert_eq!(first(ready(None), after(4)).await, DesktopAnswer::Opened);
    assert_eq!(started.elapsed(), Duration::from_secs(4));
    let late = async {
        after(6).await;
        Some(DesktopAnswer::Declined)
    };
    assert_eq!(first(late, pending()).await, DesktopAnswer::Declined);
    assert_eq!(first(ready(None), pending()).await, DesktopAnswer::Silent);
    assert_eq!(started.elapsed(), Duration::from_secs(10) + ANSWER_LIMIT);
}
