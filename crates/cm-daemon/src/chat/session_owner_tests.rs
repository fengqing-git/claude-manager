use std::io::Write;

use serde_json::json;

use super::*;

const SESSION: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";

fn id(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

fn login(account: u8, organization: u8) -> Login {
    Login {
        account: id(account),
        organization: id(organization),
    }
}

fn owned_by(logins: &[Login]) -> Owners {
    Owners {
        logins: logins.to_vec(),
        ..Owners::default()
    }
}

/// Agrees for the organizations it holds.
struct Agreed(Vec<Uuid>);

impl Consent for Agreed {
    fn has_agreed(&self, organization: Uuid) -> bool {
        self.0.contains(&organization)
    }
}

fn owner_line(login: Login) -> String {
    json!({
        "type": "session-owner",
        "accountUuid": login.account.to_string(),
        "organizationUuid": login.organization.to_string(),
        "sessionId": SESSION,
    })
    .to_string()
}

fn user_line(text: &str) -> String {
    json!({"type": "user", "sessionId": SESSION, "message": {"role": "user", "content": text}})
        .to_string()
}

fn owners_of(content: &str) -> Owners {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(content.as_bytes()).unwrap();
    read_owners(&mut file).unwrap()
}

#[test]
fn the_same_sign_in_or_nobodys_record_goes_on() {
    let me = login(1, 9);
    assert_eq!(
        judge(&owned_by(&[me]), Some(me), false, &NoConsent),
        Crossing::Resume
    );
    assert_eq!(
        judge(&Owners::default(), None, false, &NoConsent),
        Crossing::Resume,
        "an API key's record names nobody"
    );
    assert_eq!(
        judge(&owned_by(&[me, me]), Some(me), false, &NoConsent),
        Crossing::Resume
    );
}

#[test]
fn another_sign_in_starts_anew_unless_the_person_agreed_for_its_organization() {
    let (them, me) = (login(1, 9), login(2, 9));
    let owners = owned_by(&[them]);
    assert_eq!(judge(&owners, Some(me), false, &NoConsent), Crossing::Anew);
    assert_eq!(
        judge(&owners, Some(me), true, &NoConsent),
        Crossing::Anew,
        "its own account signed in as another one since"
    );
    assert_eq!(
        judge(&owners, Some(me), false, &Agreed(vec![id(9)])),
        Crossing::Agreed { from: them, to: me }
    );
    assert_eq!(
        judge(&owners, Some(me), false, &Agreed(vec![id(8)])),
        Crossing::Anew,
        "agreed for another organization"
    );
    let elsewhere = login(2, 8);
    assert_eq!(
        judge(&owners, Some(elsewhere), false, &Agreed(vec![id(8), id(9)])),
        Crossing::Anew,
        "never across organizations"
    );
    let several = owned_by(&[them, login(3, 9)]);
    assert_eq!(
        judge(&several, Some(me), false, &Agreed(vec![id(9)])),
        Crossing::Anew,
        "more than one other sign-in"
    );
}

#[test]
fn what_cannot_be_read_starts_anew_except_under_its_own_account() {
    let (them, me) = (login(1, 9), login(2, 9));
    let owners = owned_by(&[them]);
    assert_eq!(judge(&owners, None, false, &NoConsent), Crossing::Anew);
    assert_eq!(judge(&owners, None, true, &NoConsent), Crossing::Resume);
    let unreadable = Owners::unreadable();
    assert_eq!(
        judge(&unreadable, Some(me), false, &NoConsent),
        Crossing::Anew
    );
    assert_eq!(
        judge(&unreadable, Some(me), true, &NoConsent),
        Crossing::Resume
    );
    let partly = Owners {
        is_unreadable: true,
        ..owned_by(&[me])
    };
    assert_eq!(judge(&partly, Some(me), false, &NoConsent), Crossing::Anew);
    let other_and_unreadable = Owners {
        is_unreadable: true,
        ..owned_by(&[them])
    };
    assert_eq!(
        judge(&other_and_unreadable, Some(me), true, &Agreed(vec![id(9)])),
        Crossing::Anew,
        "another sign-in's, and maybe more"
    );
}

#[test]
fn history_withheld_or_from_another_organization_never_goes_on() {
    let me = login(1, 9);
    let withheld = Owners {
        is_withheld: true,
        ..owned_by(&[me])
    };
    assert_eq!(
        judge(&withheld, Some(me), true, &Agreed(vec![id(9)])),
        Crossing::Anew
    );
    let mixed = Owners {
        organizations: vec![id(9), id(8)],
        ..owned_by(&[me])
    };
    assert_eq!(judge(&mixed, Some(me), true, &NoConsent), Crossing::Anew);
    let own = Owners {
        organizations: vec![id(9)],
        ..owned_by(&[me])
    };
    assert_eq!(judge(&own, Some(me), false, &NoConsent), Crossing::Resume);
}

#[test]
fn a_record_says_whose_it_is_in_its_owner_lines() {
    let (one, two) = (login(1, 9), login(2, 9));
    let content = format!(
        "{}\n{}\n{}\n{}\n",
        user_line("hello"),
        owner_line(one),
        user_line("more"),
        owner_line(one)
    );
    assert_eq!(owners_of(&content), owned_by(&[one]));
    let content = format!("{content}{}\n", owner_line(two));
    assert_eq!(owners_of(&content), owned_by(&[one, two]));
    assert!(owners_of("").is_nobodys());
    assert!(owners_of(&format!("{}\n", user_line("hi"))).is_nobodys());
    // The last line, without its newline.
    assert_eq!(owners_of(&owner_line(two)), owned_by(&[two]));
}

#[test]
fn only_a_line_of_its_own_kind_names_an_owner() {
    let me = login(1, 9);
    let quoted = user_line(&owner_line(me));
    let said = user_line("session-owner");
    let nested = json!({
        "type": "assistant",
        "message": {"content": [{"type": "tool_use", "input": {"type": "session-owner"}}]},
    })
    .to_string();
    let content = format!("{quoted}\n{said}\n{nested}\n");
    assert!(
        owners_of(&content).is_nobodys(),
        "{:?}",
        owners_of(&content)
    );
}

#[test]
fn an_owner_line_that_cannot_be_read_is_said() {
    let broken = r#"{"type":"session-owner","accountUuid":"#;
    assert!(owners_of(&format!("{broken}\n")).is_unreadable);
    let no_organization = json!({"type": "session-owner", "accountUuid": id(1).to_string()});
    assert!(owners_of(&format!("{no_organization}\n")).is_unreadable);
    let not_an_id = json!({
        "type": "session-owner",
        "accountUuid": "someone",
        "organizationUuid": id(9).to_string(),
    });
    assert!(owners_of(&format!("{not_an_id}\n")).is_unreadable);
}

#[test]
fn other_lines_say_whose_the_history_is_too() {
    let withheld = json!({"type": "history-suppression", "sessionId": SESSION}).to_string();
    assert!(owners_of(&format!("{withheld}\n")).is_withheld);
    let credential = json!({"type": "system", "credential_org": id(7).to_string()}).to_string();
    let compacted = json!({
        "type": "system",
        "subtype": "compact_boundary",
        "compactMetadata": {"preCompactOrganizations": [id(8).to_string(), "no id"]},
        "uuid": id(3).to_string(),
    })
    .to_string();
    let hybrid = json!({
        "type": "hybrid-organization",
        "organizationUuid": id(6).to_string(),
        "sessionId": SESSION,
        "uuid": id(4).to_string(),
    })
    .to_string();
    let owners = owners_of(&format!("{credential}\n{compacted}\n{hybrid}\n"));
    assert_eq!(owners.organizations, [id(7), id(8), id(6)]);
    assert!(!owners.is_nobodys());
    let empty = json!({"type": "system", "compactMetadata": {"preCompactOrganizations": []}});
    assert!(owners_of(&format!("{empty}\n")).is_nobodys());
}

/// An owner line with a long field before or after its kind.
fn padded(login: Login, pad: usize, is_kind_first: bool) -> String {
    let ids = format!(
        r#""accountUuid":"{}","organizationUuid":"{}""#,
        login.account, login.organization
    );
    let pad = format!(r#""pad":"{}""#, "p".repeat(pad));
    let kind = r#""type":"session-owner""#;
    if is_kind_first {
        format!("{{{kind},{ids},{pad}}}")
    } else {
        format!("{{{pad},{kind},{ids}}}")
    }
}

#[test]
fn marks_and_lines_across_chunks_are_read() {
    let (one, two) = (login(1, 9), login(2, 9));
    let chunk = CHUNK as usize;
    let line = owner_line(one);
    let mark = line.find("\"session-owner\"").unwrap();
    // The mark begins three bytes before the first chunk ends.
    let filler = "x".repeat(chunk - 3 - mark - 1);
    assert_eq!(owners_of(&format!("{filler}\n{line}\n")), owned_by(&[one]));
    // The line begins in the first chunk, its mark is in the second.
    let half = "z".repeat(chunk / 2);
    let late = padded(one, chunk / 2 + 100, false);
    let content = format!("{half}\n{late}\n{}\n", owner_line(two));
    assert_eq!(owners_of(&content), owned_by(&[one, two]));
    // Its mark is in the first chunk, its end in the second.
    let early = padded(one, chunk / 2 + 100, true);
    let content = format!("{half}\n{early}\n{}\n", owner_line(two));
    assert_eq!(owners_of(&content), owned_by(&[one, two]));
}

#[test]
fn a_line_too_long_to_read_is_said() {
    let line = padded(login(1, 9), MAX_LINE as usize + 10, true);
    assert!(owners_of(&format!("{line}\n")).is_unreadable);
    let line = padded(login(1, 9), MAX_LINE as usize + 10, false);
    assert!(owners_of(&format!("{line}\n")).is_unreadable);
}

#[test]
fn linux_answers_whom_claude_code_runs_as() {
    assert_eq!(
        parse_login(
            json!({"account": id(1).to_string(), "organization": id(9).to_string()})
                .to_string()
                .as_bytes()
        ),
        Some(login(1, 9))
    );
    assert_eq!(parse_login(b"{}\n"), None);
    let someone = json!({"account": "someone", "organization": id(9).to_string()});
    assert_eq!(parse_login(someone.to_string().as_bytes()), None);
    assert_eq!(parse_login(b""), None);
}

#[cfg(unix)]
mod probe {
    use std::path::Path;

    use super::*;

    fn write(path: &Path, value: &Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value.to_string()).unwrap();
    }

    fn signed_in(home: &Path, place: &str, login: Login) {
        let (config, credentials) = match place {
            "own" => (
                home.join(".claude.json"),
                home.join(".claude/.credentials.json"),
            ),
            _ => (
                home.join(".claude-desktop/.claude.json"),
                home.join(".claude-desktop/.credentials.json"),
            ),
        };
        write(
            &config,
            &json!({"oauthAccount": {
                "accountUuid": login.account.to_string(),
                "organizationUuid": login.organization.to_string(),
                "emailAddress": "seat@example.com",
            }, "projects": {}}),
        );
        write(
            &credentials,
            &json!({"claudeAiOauth": {"accessToken": "a", "refreshToken": "r"}}),
        );
    }

    fn ask(home: &Path, place: EnginePlace, env: &[(&str, &str)]) -> Option<Login> {
        let argv = probe_argv(place);
        let mut command = std::process::Command::new(&argv[0]);
        command.args(&argv[1..]).env_clear().env("HOME", home);
        if let Ok(path) = std::env::var("PATH") {
            command.env("PATH", path);
        }
        command.envs(env.iter().copied());
        let output = cm_platform::std_child_output(&mut command).unwrap();
        assert!(output.status.success(), "{output:?}");
        parse_login(&output.stdout)
    }

    #[test]
    fn each_place_says_whom_its_stored_sign_in_names() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert_eq!(ask(home, EnginePlace::Own, &[]), None, "nobody signed in");
        signed_in(home, "own", login(1, 9));
        signed_in(home, "second", login(2, 8));
        assert_eq!(ask(home, EnginePlace::Own, &[]), Some(login(1, 9)));
        assert_eq!(ask(home, EnginePlace::Second, &[]), Some(login(2, 8)));
        let elsewhere = home.join("elsewhere");
        signed_in(&elsewhere, "own", login(3, 7));
        let config = elsewhere.to_str().unwrap().to_owned();
        std::fs::rename(
            elsewhere.join(".claude/.credentials.json"),
            elsewhere.join(".credentials.json"),
        )
        .unwrap();
        assert_eq!(
            ask(home, EnginePlace::Own, &[("CLAUDE_CONFIG_DIR", &config)]),
            Some(login(3, 7)),
            "Claude Code's own variable moves its place"
        );
    }

    #[test]
    fn a_key_an_ended_or_missing_sign_in_says_nothing() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        signed_in(home, "own", login(1, 9));
        assert_eq!(
            ask(home, EnginePlace::Own, &[("ANTHROPIC_API_KEY", "k")]),
            None
        );
        let credentials = home.join(".claude/.credentials.json");
        write(
            &credentials,
            &json!({"claudeAiOauth": {"accessToken": "a", "loginEnded": true}}),
        );
        assert_eq!(ask(home, EnginePlace::Own, &[]), None, "ended");
        write(
            &credentials,
            &json!({"claudeAiOauth": {"accessToken": "", "refreshToken": ""}}),
        );
        assert_eq!(ask(home, EnginePlace::Own, &[]), None, "blanked");
        std::fs::remove_file(&credentials).unwrap();
        assert_eq!(
            ask(home, EnginePlace::Own, &[]),
            None,
            "a copy of another's"
        );
        signed_in(home, "own", login(1, 9));
        write(
            &home.join(".claude.json"),
            &json!({"oauthAccount": {"accountUuid": id(1).to_string()}}),
        );
        assert_eq!(ask(home, EnginePlace::Own, &[]), None, "no organization");
    }
}
