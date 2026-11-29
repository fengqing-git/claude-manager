//! The real helper under this computer's `python3`, fed and read the way its SSH session is,
//! against the one-shot scripts it stands in for. Skipped without python3 3.9 or later.

mod fixture;

use std::fs;
use std::process::Command;
use std::time::Duration;

use cm_guest::ExitStatus;
use tokio::io::AsyncWriteExt;

use super::frame::{self, Query};
use super::{LAUNCH, argv, is_helper};
use fixture::{Linux, OTHER, SESSION, has_python, later, with_registrations};

const OPEN_LIMIT: usize = 64 * 1024;
const LIST_LIMIT: usize = 8 * 1024 * 1024;

#[tokio::test]
async fn answers_the_open_check_as_the_one_shot_command_does() {
    if !has_python() {
        return;
    }
    let linux = Linux::new();
    with_registrations(&linux);
    let script = linux.conversation_script();
    let helper = linux.helper(&script, crate::conversation_list::SCRIPT);

    let expected = linux.one_shot(&script, &["open"], b"");
    let answer = helper.ask(Query::Open, b"", OPEN_LIMIT).await;
    assert_eq!(answer, expected);
    let open = crate::open_conversations::parse(&answer.stdout);
    assert_eq!(open.len(), 1, "{}", answer.stdout_text());
    assert_eq!(open[0].pid, 4100);

    // Asked again, the same process answers the same.
    assert_eq!(helper.ask(Query::Open, b"", OPEN_LIMIT).await, expected);
}

#[tokio::test]
async fn fails_the_open_check_as_the_one_shot_command_does() {
    use std::os::unix::fs::PermissionsExt;

    if !has_python() {
        return;
    }
    let linux = Linux::new();
    with_registrations(&linux);
    let script = linux.conversation_script();
    let helper = linux.helper(&script, crate::conversation_list::SCRIPT);
    let sessions = linux.home.join(".claude/sessions");
    fs::set_permissions(&sessions, fs::Permissions::from_mode(0o000)).unwrap();
    let expected = linux.one_shot(&script, &["open"], b"");
    let answer = helper.ask(Query::Open, b"", OPEN_LIMIT).await;
    fs::set_permissions(&sessions, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(expected.status, ExitStatus::Code(1));
    assert!(
        expected
            .stderr_text()
            .contains("cannot tell which conversations are open")
    );
    assert_eq!(answer, expected);
    assert!(
        !helper.connection.is_ended(),
        "a failed question is no broken helper"
    );
}

#[tokio::test]
async fn answers_the_listing_as_the_one_shot_command_does() {
    if !has_python() {
        return;
    }
    let linux = Linux::new();
    let size = linux.transcript("-home-zoe-app", SESSION, "Fix the login", 1_000);
    linux.transcript("-home-zoe-site", OTHER, "Newer", 2_000);
    fs::write(
        linux
            .home
            .join(".claude/projects/-home-zoe-app/notes.jsonl"),
        b"{}\n",
    )
    .unwrap();
    let helper = linux.helper(
        crate::conversation_files::SCRIPT,
        crate::conversation_list::SCRIPT,
    );

    for known in [String::new(), format!("{SESSION} 1000000 {size}\n")] {
        let expected = linux.one_shot(crate::conversation_list::SCRIPT, &[], known.as_bytes());
        let answer = helper.ask(Query::List, known.as_bytes(), LIST_LIMIT).await;
        assert_eq!(answer, expected, "{}", answer.stderr_text());
        let listing = crate::conversation_list::parse(&answer.stdout);
        assert!(!listing.is_partial);
        assert_eq!(listing.transcripts.len(), 2);
    }
}

#[tokio::test]
async fn cuts_each_stream_at_the_limit_as_a_command_is_cut() {
    if !has_python() {
        return;
    }
    let linux = Linux::new();
    with_registrations(&linux);
    let script = linux.conversation_script();
    let helper = linux.helper(&script, crate::conversation_list::SCRIPT);
    let whole = linux.one_shot(&script, &["open"], b"");
    let answer = helper.ask(Query::Open, b"", 10).await;
    assert!(answer.truncated);
    assert_eq!(answer.stdout, whole.stdout[..10]);
    assert!(answer.status.is_success());
}

#[tokio::test]
async fn answers_a_quick_question_while_a_listing_is_slow() {
    if !has_python() {
        return;
    }
    let linux = Linux::new();
    with_registrations(&linux);
    let gate = linux.home.join("gate");
    let slow_list = crate::conversation_list::SCRIPT.replacen(
        "def main():\n",
        &format!(
            "def main():\n    while not os.path.exists({gate:?}):\n        time.sleep(0.01)\n"
        ),
        1,
    );
    let helper = linux.helper(&linux.conversation_script(), &slow_list);

    let listing = helper.connection.ask(Query::List, b"", LIST_LIMIT, later());
    tokio::pin!(listing);
    // One poll sends the listing's request, ahead of the open check.
    assert!(
        tokio::time::timeout(Duration::ZERO, &mut listing)
            .await
            .is_err()
    );
    let open = helper.ask(Query::Open, b"", OPEN_LIMIT).await;
    assert_eq!(crate::open_conversations::parse(&open.stdout).len(), 1);
    assert!(
        tokio::time::timeout(Duration::ZERO, &mut listing)
            .await
            .is_err(),
        "the listing still waits for its gate"
    );
    fs::write(&gate, b"").unwrap();
    let listed = listing.await.unwrap();
    assert!(listed.status.is_success(), "{}", listed.stderr_text());
    assert!(
        listed
            .stdout
            .ends_with(b"{\"done\":true,\"partial\":false}\n")
    );
}

async fn exit_code(child: &mut tokio::process::Child) -> Option<i32> {
    tokio::time::timeout(Duration::from_secs(20), child.wait())
        .await
        .unwrap()
        .unwrap()
        .code()
}

#[tokio::test]
async fn ends_when_its_input_does() {
    if !has_python() {
        return;
    }
    let linux = Linux::new();
    let mut child = cm_platform::spawn_child(&mut linux.helper_command()).unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let sources = frame::sources(
        crate::conversation_files::SCRIPT,
        crate::conversation_list::SCRIPT,
    );
    stdin.write_all(&sources).await.unwrap();
    stdin
        .write_all(&frame::request(1, Query::Open, OPEN_LIMIT, b""))
        .await
        .unwrap();
    drop(stdin);
    assert_eq!(exit_code(&mut child).await, Some(0));
}

#[tokio::test]
async fn ends_at_a_request_it_does_not_understand() {
    if !has_python() {
        return;
    }
    let linux = Linux::new();
    for request in [
        &b"1 rm 10 0\n"[..],
        b"1 open -1 0\n",
        b"1 open 10\n",
        b"1 list 99999999999 0\n",
    ] {
        let mut child = cm_platform::spawn_child(&mut linux.helper_command()).unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(&frame::sources("", "")).await.unwrap();
        stdin.write_all(request).await.unwrap();
        assert_eq!(
            exit_code(&mut child).await,
            Some(2),
            "{}",
            String::from_utf8_lossy(request)
        );
    }
}

#[test]
fn runs_the_python3_of_the_one_shot_commands() {
    use std::os::unix::fs::PermissionsExt;

    if !has_python() {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let own = home.join(".local/bin");
    fs::create_dir_all(&own).unwrap();
    let other = own.join("python3");
    fs::write(&other, "#!/bin/sh\necho someone else\n").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    let output = cm_platform::std_child_output(
        Command::new("sh")
            .args(["-c", LAUNCH, "sh", "print('the usual one')"])
            .env("HOME", home)
            .env("PATH", format!("{}:{path}", own.display())),
    )
    .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "the usual one\n");
}

#[test]
fn never_names_the_program_it_serves() {
    let launched = argv().concat().to_ascii_lowercase();
    assert!(!launched.contains("claude"));
    assert!(is_helper(&argv()));
}
