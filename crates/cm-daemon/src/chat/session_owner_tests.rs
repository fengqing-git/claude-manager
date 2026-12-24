use std::io::Write;

use futures::future::BoxFuture;
use serde_json::json;
use tokio::time::Instant;

use super::*;

const SESSION: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
/// Whom a `claude` runs as when that cannot be told.
const UNKNOWN: Option<RunsAs> = None;

fn id(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

fn login(account: u8, organization: u8) -> Login {
    Login {
        account: id(account),
        organization: id(organization),
    }
}

fn signed_in_as(account: u8, organization: u8) -> Option<RunsAs> {
    Some(RunsAs::SignIn(login(account, organization)))
}

fn owned_by(logins: &[Login]) -> Owners {
    Owners {
        logins: logins.to_vec(),
        ..Owners::default()
    }
}

fn owned_by_a_key() -> Owners {
    Owners {
        names_key: true,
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

/// An owner line as Claude Code writes it while it works with an API key.
fn key_line() -> String {
    json!({"type": "session-owner", "accountUuid": "ANTHROPIC_API_KEY"}).to_string()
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
    for taker in [signed_in_as(1, 9), Some(RunsAs::Key), UNKNOWN] {
        assert_eq!(
            judge(&Owners::default(), taker, false, &NoConsent),
            Crossing::Resume,
            "an older Claude Code's record names nobody: {taker:?}"
        );
    }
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
fn from_one_key_to_another_it_goes_on() {
    for is_own in [true, false] {
        assert_eq!(
            judge(&owned_by_a_key(), Some(RunsAs::Key), is_own, &NoConsent),
            Crossing::Resume,
            "own: {is_own}"
        );
    }
}

#[test]
fn between_a_key_and_a_sign_in_it_starts_anew_under_its_own_account_too() {
    let me = login(1, 9);
    let agreed = Agreed(vec![id(9)]);
    for is_own in [true, false] {
        assert_eq!(
            judge(&owned_by_a_key(), Some(me), is_own, &agreed),
            Crossing::Anew,
            "a key's, taken up by a sign-in; own: {is_own}"
        );
        assert_eq!(
            judge(&owned_by(&[me]), Some(RunsAs::Key), is_own, &agreed),
            Crossing::Anew,
            "a sign-in's, taken up by a key; own: {is_own}"
        );
    }
}

#[test]
fn what_a_key_and_a_sign_in_both_wrote_never_goes_on() {
    let both = Owners {
        names_key: true,
        ..owned_by(&[login(1, 9)])
    };
    for taker in [signed_in_as(1, 9), Some(RunsAs::Key), UNKNOWN] {
        for is_own in [true, false] {
            assert_eq!(
                judge(&both, taker, is_own, &Agreed(vec![id(9)])),
                Crossing::Anew,
                "{taker:?}, own: {is_own}"
            );
        }
    }
}

#[test]
fn a_keys_record_that_cannot_be_compared_goes_on_only_under_its_own_account() {
    let of_an_organization = Owners {
        organizations: vec![id(9)],
        ..owned_by_a_key()
    };
    let partly = Owners {
        is_unreadable: true,
        ..owned_by_a_key()
    };
    let key = Some(RunsAs::Key);
    for (owners, taker) in [
        (owned_by_a_key(), UNKNOWN),
        (of_an_organization, key),
        (partly, key),
    ] {
        assert_eq!(judge(&owners, taker, true, &NoConsent), Crossing::Resume);
        assert_eq!(judge(&owners, taker, false, &NoConsent), Crossing::Anew);
    }
}

#[test]
fn what_cannot_be_read_starts_anew_except_under_its_own_account() {
    let (them, me) = (login(1, 9), login(2, 9));
    let owners = owned_by(&[them]);
    assert_eq!(judge(&owners, UNKNOWN, false, &NoConsent), Crossing::Anew);
    assert_eq!(judge(&owners, UNKNOWN, true, &NoConsent), Crossing::Resume);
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
fn a_record_says_that_a_key_wrote_it() {
    let me = login(1, 9);
    let of_a_key = format!("{}\n{}\n", key_line(), user_line("hello"));
    assert_eq!(owners_of(&of_a_key), owned_by_a_key());
    let no_organization = json!({
        "type": "session-owner",
        "accountUuid": "ANTHROPIC_API_KEY",
        "organizationUuid": null,
    });
    assert_eq!(owners_of(&no_organization.to_string()), owned_by_a_key());
    let copied = format!("{of_a_key}{}\n", owner_line(me));
    let both = Owners {
        names_key: true,
        ..owned_by(&[me])
    };
    assert_eq!(owners_of(&copied), both);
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
    // No id, nor a key's line as it is known: that names no organization.
    for account in ["someone", "apiKeyHelper", "ANTHROPIC_API_KEY"] {
        let not_an_id = json!({
            "type": "session-owner",
            "accountUuid": account,
            "organizationUuid": id(9).to_string(),
        });
        let owners = owners_of(&format!("{not_an_id}\n"));
        assert_eq!(owners, Owners::unreadable(), "{account}");
    }
    let without_organization = json!({"type": "session-owner", "accountUuid": "apiKeyHelper"});
    let owners = owners_of(&format!("{without_organization}\n"));
    assert_eq!(owners, Owners::unreadable());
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
        parse_answer(
            json!({"account": id(1).to_string(), "organization": id(9).to_string()})
                .to_string()
                .as_bytes()
        ),
        signed_in_as(1, 9)
    );
    assert_eq!(parse_answer(b"{\"key\": true}\n"), Some(RunsAs::Key));
    assert_eq!(parse_answer(b"{\"key\": false}\n"), None);
    assert_eq!(parse_answer(b"{}\n"), None);
    let someone = json!({"account": "someone", "organization": id(9).to_string()});
    assert_eq!(parse_answer(someone.to_string().as_bytes()), None);
    assert_eq!(parse_answer(b""), None);
}

fn account(n: u8) -> InstanceId {
    InstanceId::from(id(n))
}

/// What an account's Linux says after so many seconds.
fn says(runs_as: Option<RunsAs>, seconds: u64) -> BoxFuture<'static, Option<RunsAs>> {
    Box::pin(async move {
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        runs_as
    })
}

/// One whose Linux hangs, until the daemon gives up on it.
fn hangs() -> BoxFuture<'static, Option<RunsAs>> {
    says(None, PROBE_TIME.as_secs())
}

#[tokio::test(start_paused = true)]
async fn all_are_asked_at_once_and_one_that_hangs_holds_up_nobody() {
    let asked = vec![
        (account(1), says(signed_in_as(2, 9), 4)),
        (account(2), hangs()),
        (account(3), says(signed_in_as(1, 9), 3)),
    ];
    let began = Instant::now();
    let found = those_of_its_owner(&owned_by(&[login(1, 9)]), asked).await;
    assert_eq!(found, [account(3)]);
    assert_eq!(began.elapsed().as_secs(), SAYS_WITHIN.as_secs());
}

#[tokio::test(start_paused = true)]
async fn those_that_say_so_in_time_keep_their_order() {
    let too_late = SAYS_WITHIN.as_secs() + 1;
    let asked = vec![
        (account(1), says(signed_in_as(1, 9), 4)),
        (account(2), says(signed_in_as(1, 9), too_late)),
        (account(3), says(signed_in_as(1, 9), 1)),
    ];
    let found = those_of_its_owner(&owned_by(&[login(1, 9)]), asked).await;
    assert_eq!(found, [account(1), account(3)]);
}

#[tokio::test(start_paused = true)]
async fn a_keys_record_is_for_the_accounts_that_work_with_one() {
    let asked = vec![
        (account(1), says(signed_in_as(1, 9), 1)),
        (account(2), says(Some(RunsAs::Key), 1)),
        (account(3), says(UNKNOWN, 1)),
    ];
    let found = those_of_its_owner(&owned_by_a_key(), asked).await;
    assert_eq!(found, [account(2)]);
}

#[cfg(unix)]
mod probe {
    use std::path::Path;

    use super::*;

    /// Made up. Claude Code keeps the last twenty characters of one it asked about.
    const KEY: &str = "a-made-up-key-0123456789abcdefghij";
    const KEY_END: &str = "0123456789abcdefghij";
    const KEY_SET: (&str, &str) = ("ANTHROPIC_API_KEY", KEY);

    fn write(path: &Path, value: &Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value.to_string()).unwrap();
    }

    /// The config and the credentials of `place`.
    fn files(home: &Path, place: EnginePlace) -> (PathBuf, PathBuf) {
        match place {
            EnginePlace::Own => (
                home.join(".claude.json"),
                home.join(".claude/.credentials.json"),
            ),
            EnginePlace::Second => (
                home.join(".claude-desktop/.claude.json"),
                home.join(".claude-desktop/.credentials.json"),
            ),
        }
    }

    /// Signs `login` in there, where the person answered so about keys.
    fn answered(home: &Path, place: EnginePlace, login: Login, about_keys: &Value) {
        let (config, credentials) = files(home, place);
        write(
            &config,
            &json!({"oauthAccount": {
                "accountUuid": login.account.to_string(),
                "organizationUuid": login.organization.to_string(),
                "emailAddress": "seat@example.com",
            }, "projects": {}, "customApiKeyResponses": about_keys}),
        );
        write(
            &credentials,
            &json!({"claudeAiOauth": {"accessToken": "a", "refreshToken": "r"}}),
        );
    }

    fn signed_in(home: &Path, place: EnginePlace, login: Login) {
        answered(home, place, login, &json!({"approved": [], "rejected": []}));
    }

    /// Signed in as (1, 9), the key approved.
    fn approved(home: &Path, place: EnginePlace) {
        let answers = json!({"approved": [KEY_END], "rejected": []});
        answered(home, place, login(1, 9), &answers);
    }

    fn printed(home: &Path, place: EnginePlace, env: &[(&str, &str)]) -> String {
        let argv = probe_argv(place);
        let mut command = std::process::Command::new(&argv[0]);
        command.args(&argv[1..]).env_clear().env("HOME", home);
        if let Ok(path) = std::env::var("PATH") {
            command.env("PATH", path);
        }
        command.envs(env.iter().copied());
        let output = cm_platform::std_child_output(&mut command).unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn ask(home: &Path, place: EnginePlace, env: &[(&str, &str)]) -> Option<RunsAs> {
        parse_answer(printed(home, place, env).as_bytes())
    }

    #[test]
    fn each_place_says_whom_its_stored_sign_in_names() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert_eq!(ask(home, EnginePlace::Own, &[]), None, "nobody signed in");
        signed_in(home, EnginePlace::Own, login(1, 9));
        signed_in(home, EnginePlace::Second, login(2, 8));
        assert_eq!(ask(home, EnginePlace::Own, &[]), signed_in_as(1, 9));
        assert_eq!(ask(home, EnginePlace::Second, &[]), signed_in_as(2, 8));
        let elsewhere = home.join("elsewhere");
        signed_in(&elsewhere, EnginePlace::Own, login(3, 7));
        let config = elsewhere.to_str().unwrap().to_owned();
        std::fs::rename(
            elsewhere.join(".claude/.credentials.json"),
            elsewhere.join(".credentials.json"),
        )
        .unwrap();
        assert_eq!(
            ask(home, EnginePlace::Own, &[("CLAUDE_CONFIG_DIR", &config)]),
            signed_in_as(3, 7),
            "Claude Code's own variable moves its place"
        );
    }

    #[test]
    fn an_ended_or_missing_sign_in_says_nothing() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        signed_in(home, EnginePlace::Own, login(1, 9));
        let (config, credentials) = files(home, EnginePlace::Own);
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
        signed_in(home, EnginePlace::Own, login(1, 9));
        write(
            &config,
            &json!({"oauthAccount": {"accountUuid": id(1).to_string()}}),
        );
        assert_eq!(ask(home, EnginePlace::Own, &[]), None, "no organization");
    }

    #[test]
    fn a_key_the_person_approved_is_told_but_never_printed() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        approved(home, EnginePlace::Own);
        let printed = printed(home, EnginePlace::Own, &[KEY_SET]);
        assert_eq!(printed, "{\"key\": true}\n");
        assert_eq!(parse_answer(printed.as_bytes()), Some(RunsAs::Key));
        assert_eq!(ask(home, EnginePlace::Own, &[]), signed_in_as(1, 9));
    }

    #[test]
    fn a_key_counts_by_what_the_person_answered_in_that_place() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let rejected = json!({"approved": ["another-key's-end"], "rejected": [KEY_END]});
        answered(home, EnginePlace::Own, login(1, 9), &rejected);
        assert_eq!(
            ask(home, EnginePlace::Own, &[KEY_SET]),
            signed_in_as(1, 9),
            "as without the key"
        );
        let (_, credentials) = files(home, EnginePlace::Own);
        std::fs::remove_file(credentials).unwrap();
        assert_eq!(ask(home, EnginePlace::Own, &[KEY_SET]), None);

        approved(home, EnginePlace::Own);
        signed_in(home, EnginePlace::Second, login(2, 8));
        assert_eq!(
            ask(home, EnginePlace::Second, &[KEY_SET]),
            None,
            "Claude Code would ask about it there first"
        );
        approved(home, EnginePlace::Second);
        let second = ask(home, EnginePlace::Second, &[KEY_SET]);
        assert_eq!(second, Some(RunsAs::Key));
    }

    #[test]
    fn what_comes_before_a_key_says_nothing() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        approved(home, EnginePlace::Own);
        for before in [
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDE_CODE_USE_ANTHROPIC_AWS",
            "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_FOUNDRY",
            "CLAUDE_CODE_USE_MANTLE",
            "CLAUDE_CODE_USE_VERTEX",
        ] {
            let env = [KEY_SET, (before, "1")];
            assert_eq!(ask(home, EnginePlace::Own, &env), None, "{before}");
        }
    }

    #[test]
    fn what_comes_after_a_key_says_nothing_without_one() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        approved(home, EnginePlace::Own);
        for after in [
            "CLAUDE_CODE_OAUTH_TOKEN",
            "ANTHROPIC_PROFILE",
            "ANTHROPIC_FEDERATION_RULE_ID",
        ] {
            let with_key = ask(home, EnginePlace::Own, &[KEY_SET, (after, "x")]);
            assert_eq!(with_key, Some(RunsAs::Key), "{after}");
            let without = ask(home, EnginePlace::Own, &[(after, "x")]);
            assert_eq!(without, None, "{after}");
        }
        let settings = home.join(".claude/settings.json");
        write(&settings, &json!({"apiKeyHelper": "/bin/print-a-key"}));
        let with_key = ask(home, EnginePlace::Own, &[KEY_SET]);
        assert_eq!(with_key, Some(RunsAs::Key));
        assert_eq!(ask(home, EnginePlace::Own, &[]), None);
    }

    #[test]
    fn what_the_users_settings_set_counts_in_both_places() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        approved(home, EnginePlace::Own);
        approved(home, EnginePlace::Second);
        let settings = home.join(".claude/settings.json");
        let kept = home.join("kept/settings.json");
        write(&kept, &json!({"env": {"ANTHROPIC_API_KEY": KEY}}));
        std::os::unix::fs::symlink(&kept, &settings).unwrap();
        for place in [EnginePlace::Own, EnginePlace::Second] {
            assert_eq!(ask(home, place, &[]), Some(RunsAs::Key), "{place:?}");
        }
        write(&kept, &json!({"env": {"ANTHROPIC_API_KEY": ""}}));
        assert_eq!(
            ask(home, EnginePlace::Own, &[KEY_SET]),
            signed_in_as(1, 9),
            "an empty one cancels the key"
        );
        std::fs::write(&kept, "no settings").unwrap();
        assert_eq!(ask(home, EnginePlace::Own, &[]), None, "unreadable");
    }
}
