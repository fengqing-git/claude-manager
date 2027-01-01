//! `find.py` on records and registrations as Claude Code 2.1.358 writes them.

use std::path::Path;

use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

const ORIGINAL: &str = "11111111-2222-4333-8444-555555555555";
const COPY: &str = "22222222-2222-4333-8444-555555555555";
const LATER: &str = "33333333-2222-4333-8444-555555555555";
const HERS: &str = "aaaaaaaa-1111-4111-8111-111111111111";
const HIS: &str = "bbbbbbbb-1111-4111-8111-111111111111";
const THEIRS: &str = "cccccccc-1111-4111-8111-111111111111";
const RENDEZVOUS: &str = "/run/cm-1/s-1";
const MADE_TITLE: &str = "Plan the release (Branch)";

/// An account's Linux: its records, and the Claude Codes that run in it.
struct Linux(tempfile::TempDir);

impl Linux {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let path = self.0.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn record(&self, session: &str, rows: &[Value]) {
        let lines: String = rows.iter().map(|row| format!("{row}\n")).collect();
        let path = format!(".claude/projects/-work-app/{session}.jsonl");
        self.write(&path, lines.as_bytes());
    }

    /// The conversation that is `hers`, and the copy of it that `owner` got.
    fn copied_for(owner: &Value) -> Self {
        let linux = Self::new();
        linux.record(ORIGINAL, &own(ORIGINAL, HERS));
        linux.record(COPY, &made_of(ORIGINAL, COPY, owner, MADE_TITLE));
        linux
    }

    /// The Claude Code `pid` was started with `rendezvous` and says it is in `session`.
    fn runs(&self, pid: u32, rendezvous: &str, session: &str) {
        let settings = json!({"env": {"CM_RENDEZVOUS": rendezvous}});
        let command = format!("/usr/bin/claude\0--settings\0{settings}\0--resume\0{ORIGINAL}\0");
        self.write(&format!("proc/{pid}/cmdline"), command.as_bytes());
        let registration = json!({"pid": pid, "sessionId": session, "kind": "interactive"});
        let path = format!(".claude/sessions/{pid}.json");
        self.write(&path, registration.to_string().as_bytes());
    }

    fn find(&self, original: &str, candidate: &Candidate) -> Option<AccountCopy> {
        self.find_with(None, original, candidate)
    }

    /// Where Claude Code was told to keep its own in `config`.
    fn find_with(
        &self,
        config: Option<&Path>,
        original: &str,
        candidate: &Candidate,
    ) -> Option<AccountCopy> {
        let mut argv = argv(original, candidate);
        let processes = self.0.path().join("proc");
        let script = argv[3].replace(r#"PROC = "/proc""#, &format!("PROC = {processes:?}"));
        assert_ne!(
            script, argv[3],
            "it would look at this computer's processes"
        );
        argv[3] = script;
        parse(original, &answer(&argv, self.0.path(), config))
    }

    fn is_copy(&self, original: &str, session: &str) -> bool {
        self.find(original, &Candidate::Session(session.to_owned()))
            .is_some()
    }

    fn of_launch(&self) -> Option<AccountCopy> {
        self.find(ORIGINAL, &Candidate::OfLaunch(RENDEZVOUS.to_owned()))
    }
}

fn answer(argv: &[String], home: &Path, config: Option<&Path>) -> Vec<u8> {
    let mut command = std::process::Command::new(&argv[0]);
    command.args(&argv[1..]).env_clear().env("HOME", home);
    command.envs(config.map(|config| ("CLAUDE_CONFIG_DIR", config)));
    if let Ok(path) = std::env::var("PATH") {
        command.env("PATH", path);
    }
    let output = cm_platform::std_child_output(&mut command).unwrap();
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

fn owner(session: &str, account: &str) -> Value {
    json!({"type": "session-owner", "accountUuid": account,
        "organizationUuid": "99999999-1111-4111-8111-111111111111", "sessionId": session})
}

fn said(session: &str) -> Value {
    json!({"type": "user", "uuid": "00000000-0000-4000-8000-000000000001", "cwd": "/work/app",
        "sessionId": session, "message": {"role": "user", "content": "Plan the release"}})
}

fn own(session: &str, account: &str) -> Vec<Value> {
    let owner = owner(session, account);
    vec![owner.clone(), said(session), owner]
}

/// What Claude Code writes as it goes on with `original` as `session`.
fn made_of(original: &str, session: &str, owner: &Value, title: &str) -> Vec<Value> {
    let mut said = said(session);
    said["forkedFrom"] = json!({"sessionId": original, "messageUuid": said["uuid"]});
    vec![
        owner.clone(),
        json!({"type": "api-request-route", "sessionId": session}),
        said,
        json!({"type": "custom-title", "customTitle": title, "sessionId": session}),
        json!({"type": "agent-name", "agentName": title, "sessionId": session}),
        owner.clone(),
    ]
}

fn copy(from: &str, session: &str, title: &str) -> Option<AccountCopy> {
    Some(AccountCopy {
        from: from.to_owned(),
        session: session.to_owned(),
        made_title: Some(title.to_owned()),
    })
}

#[test]
fn the_copy_for_another_account_is_found_by_its_id_and_by_its_launch() {
    let linux = Linux::copied_for(&owner(COPY, HIS));
    let found = copy(ORIGINAL, COPY, MADE_TITLE);
    let by_id = Candidate::Session(COPY.to_owned());
    assert_eq!(linux.find(ORIGINAL, &by_id), found);

    assert_eq!(linux.of_launch(), None, "nothing runs");
    linux.runs(41, RENDEZVOUS, ORIGINAL);
    assert_eq!(linux.of_launch(), None, "the question is not answered");
    linux.runs(41, RENDEZVOUS, COPY);
    assert_eq!(linux.of_launch(), found);
}

#[test]
fn another_claude_code_in_the_copy_says_nothing_of_this_one() {
    let linux = Linux::copied_for(&owner(COPY, HIS));
    linux.runs(41, RENDEZVOUS, ORIGINAL);
    linux.runs(42, "/run/cm-1/s-12", COPY);
    assert_eq!(linux.of_launch(), None);
}

#[test]
fn a_branch_belongs_to_whom_the_original_does() {
    let linux = Linux::copied_for(&owner(COPY, HERS));
    linux.runs(41, RENDEZVOUS, COPY);
    assert!(!linux.is_copy(ORIGINAL, COPY));
    assert_eq!(linux.of_launch(), None);

    // Whose the original is now is what its record said last.
    let linux = Linux::copied_for(&owner(COPY, HIS));
    let mut rows = own(ORIGINAL, HERS);
    rows.push(owner(ORIGINAL, HIS));
    linux.record(ORIGINAL, &rows);
    assert!(!linux.is_copy(ORIGINAL, COPY));
}

#[test]
fn what_does_not_say_it_is_the_copy_is_not_taken_for_one() {
    let linux = Linux::copied_for(&owner(COPY, HIS));
    assert!(!linux.is_copy(ORIGINAL, LATER), "it has no record");
    // As `--fork-session` and `/clear` leave it.
    linux.record(LATER, &own(LATER, HIS));
    assert!(!linux.is_copy(ORIGINAL, LATER));
    // Older versions of Claude Code do not note whose a conversation is.
    linux.record(ORIGINAL, &[said(ORIGINAL)]);
    assert!(!linux.is_copy(ORIGINAL, COPY));
}

#[test]
fn a_copy_of_a_copy_goes_on_from_that_one() {
    let linux = Linux::copied_for(&owner(COPY, HIS));
    let title = "Plan the release (Branch 2)";
    // For a third account, or back to the first.
    for whose in [THEIRS, HERS] {
        linux.record(LATER, &made_of(COPY, LATER, &owner(LATER, whose), title));
        let later = Candidate::Session(LATER.to_owned());
        assert_eq!(linux.find(COPY, &later), copy(COPY, LATER, title));
        assert_eq!(linux.find(ORIGINAL, &later), None);
    }
}

/// Linux may be asked only once the person gave it a title of theirs.
#[test]
fn the_title_is_the_one_claude_code_made() {
    let linux = Linux::copied_for(&owner(COPY, HIS));
    let mut rows = made_of(ORIGINAL, COPY, &owner(COPY, HIS), MADE_TITLE);
    rows.push(json!({"type": "custom-title", "customTitle": "Release desk", "sessionId": COPY}));
    linux.record(COPY, &rows);
    let by_id = Candidate::Session(COPY.to_owned());
    let found = linux.find(ORIGINAL, &by_id);
    assert_eq!(found, copy(ORIGINAL, COPY, MADE_TITLE));
}

#[test]
fn a_title_that_ends_in_half_a_character_is_read() {
    let linux = Linux::copied_for(&owner(COPY, HIS));
    let rows = made_of(ORIGINAL, COPY, &owner(COPY, HIS), "Plan HALF (Branch)");
    let rows: Vec<String> = rows.iter().map(Value::to_string).collect();
    let rows = rows.join("\n").replace("HALF", "\\ud83d");
    let path = format!(".claude/projects/-work-app/{COPY}.jsonl");
    linux.write(&path, rows.as_bytes());
    let by_id = Candidate::Session(COPY.to_owned());
    let found = linux.find(ORIGINAL, &by_id);
    assert_eq!(found, copy(ORIGINAL, COPY, "Plan \u{fffd} (Branch)"));
}

#[test]
fn claude_code_may_keep_its_own_elsewhere() {
    let linux = Linux::copied_for(&owner(COPY, HIS));
    linux.runs(41, RENDEZVOUS, COPY);
    let (own, elsewhere) = (linux.0.path().join(".claude"), linux.0.path().join("own"));
    std::fs::rename(own, &elsewhere).unwrap();
    let launch = Candidate::OfLaunch(RENDEZVOUS.to_owned());
    assert_eq!(linux.of_launch(), None);
    let found = linux.find_with(Some(&elsewhere), ORIGINAL, &launch);
    assert_eq!(found, copy(ORIGINAL, COPY, MADE_TITLE));
}
