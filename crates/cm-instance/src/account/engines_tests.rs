use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use super::*;

const CLI: &str = "cli@example.com";
const DESK: &str = "desk@example.com";

fn place(login: CliLogin, email: Option<&str>) -> PlaceSignIn {
    PlaceSignIn {
        login,
        kind: None,
        key: None,
        email: email.map(str::to_owned),
        has_ended: false,
        organization: None,
    }
}

fn ended(email: &str) -> PlaceSignIn {
    PlaceSignIn {
        has_ended: true,
        ..place(CliLogin::Stored, Some(email))
    }
}

fn decided(cli: PlaceSignIn, second: Option<PlaceSignIn>, desktop: Option<&str>) -> Engines {
    SignIns {
        cli,
        second,
        desktop: desktop.map(str::to_owned),
        ..SignIns::default()
    }
    .engines()
}

fn ready(email: &str) -> EngineStanding {
    EngineStanding::Ready {
        email: Some(email.to_owned()),
    }
}

fn unauthorized(authorized_as: Option<&str>) -> EngineStanding {
    EngineStanding::NeedsAuthorization {
        email: DESK.to_owned(),
        authorized_as: authorized_as.map(str::to_owned),
    }
}

#[test]
fn without_claude_desktop_only_claude_codes_own_sign_in_counts() {
    let nobody = decided(place(CliLogin::None, None), None, None);
    assert_eq!(nobody.cli, EngineStanding::SignedOut);
    assert_eq!(nobody.desktop, EngineStanding::SignedOut);
    let signed_in = decided(place(CliLogin::Stored, Some(CLI)), None, None);
    assert_eq!(signed_in.cli, ready(CLI));
    assert_eq!(signed_in.desktop, EngineStanding::SignedOut);
    let key = decided(place(CliLogin::Configured, None), None, None);
    assert_eq!(key.cli, EngineStanding::Ready { email: None });
    // What was authorized for an account Claude Desktop left is nobody's engine.
    let left = decided(
        place(CliLogin::Stored, Some(CLI)),
        Some(place(CliLogin::Stored, Some(DESK))),
        None,
    );
    assert_eq!(left.desktop, EngineStanding::SignedOut);
}

#[test]
fn the_same_account_is_one_sign_in() {
    let same = decided(
        place(CliLogin::Stored, Some("Desk@Example.com")),
        None,
        Some(DESK),
    );
    assert!(same.is_one_sign_in);
    assert_eq!(same.cli, same.desktop);
    assert_eq!(same.desktop_place, EnginePlace::Own);
    let over = decided(ended(DESK), None, Some(DESK));
    assert!(over.is_one_sign_in);
    assert!(matches!(over.desktop, EngineStanding::Ended { .. }));
    let elsewhere = decided(
        ended(DESK),
        Some(place(CliLogin::Stored, Some(DESK))),
        Some(DESK),
    );
    assert_eq!(elsewhere.desktop, ready(DESK));
    assert_eq!(elsewhere.desktop_place, EnginePlace::Second);
}

#[test]
fn claude_desktop_alone_is_authorized_in_claude_codes_own_place() {
    let first = decided(place(CliLogin::None, Some(DESK)), None, Some(DESK));
    assert_eq!(first.cli, EngineStanding::SignedOut);
    assert_eq!(first.desktop, unauthorized(None));
    assert_eq!(first.desktop_place, EnginePlace::Own);
    // Signed out of Claude Code since: what was authorized for it stays good.
    let second = decided(
        place(CliLogin::None, None),
        Some(place(CliLogin::Stored, Some(DESK))),
        Some(DESK),
    );
    assert_eq!(second.desktop, ready(DESK));
    assert_eq!(second.desktop_place, EnginePlace::Second);
}

#[test]
fn another_account_gets_a_place_of_its_own() {
    let other = place(CliLogin::Stored, Some(CLI));
    let before = decided(other.clone(), None, Some(DESK));
    assert_eq!(before.cli, ready(CLI));
    assert_eq!(before.desktop, unauthorized(None));
    assert_eq!(before.desktop_place, EnginePlace::Second);
    let after = decided(
        other.clone(),
        Some(place(CliLogin::Stored, Some(DESK))),
        Some(DESK),
    );
    assert_eq!(after.desktop, ready(DESK));
    assert!(!after.is_one_sign_in);
    let over = decided(other.clone(), Some(ended(DESK)), Some(DESK));
    assert!(matches!(over.desktop, EngineStanding::Ended { .. }));
    // Claude Desktop signed in to another account since.
    let moved = decided(
        other,
        Some(place(CliLogin::Stored, Some("before@example.com"))),
        Some(DESK),
    );
    assert_eq!(moved.desktop, unauthorized(Some("before@example.com")));
    assert_eq!(moved.desktop_place, EnginePlace::Second);
    let key = decided(place(CliLogin::Configured, Some(DESK)), None, Some(DESK));
    assert_eq!(key.desktop, unauthorized(None));
    assert_eq!(
        key.desktop_place,
        EnginePlace::Second,
        "the key stays the CLI's"
    );
}

#[test]
fn only_what_the_script_prints_is_taken() {
    assert_eq!(parse(""), None);
    assert_eq!(parse("[]"), None);
    assert_eq!(parse(r#"{"cli":{"login":"other"}}"#), None);
    let read = parse(
        &json!({
            "cli": {"login": "stored", "email": "not an address", "ended": false},
            "second": {"login": "none", "ended": false},
            "desktop": "two@example.com\nlines@example.com",
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(read.cli.email, None);
    assert_eq!(read.desktop, None);
    let copied =
        parse(r#"{"cli":{"login":"none","email":"desk@example.com","ended":false}}"#).unwrap();
    assert_eq!(copied.desktop.as_deref(), Some(DESK));
    assert!(!copied.desktop_uses_api && !copied.has_desktop);
    assert!(!copied.is_unanswered);
    let silent = parse(r#"{"cli":{"login":"stored","ended":true},"unanswered":true}"#).unwrap();
    assert!(silent.is_unanswered);
}

fn keyed(kind: SignInKind) -> PlaceSignIn {
    PlaceSignIn {
        kind: Some(kind),
        ..place(CliLogin::Configured, None)
    }
}

#[test]
fn a_key_or_a_token_works_whatever_became_of_the_account() {
    let nobody = EngineStanding::Ready { email: None };
    for kind in [SignInKind::Api, SignInKind::Token] {
        for held in [
            keyed(kind),
            PlaceSignIn {
                kind: Some(kind),
                ..place(CliLogin::Stored, Some(CLI))
            },
            PlaceSignIn {
                kind: Some(kind),
                ..ended(CLI)
            },
        ] {
            let found = decided(held.clone(), None, None);
            assert_eq!(found.cli, nobody, "{held:?}");
            assert_eq!(found.desktop, EngineStanding::SignedOut);
        }
    }
    // The gateway is taken away again.
    assert!(matches!(
        decided(ended(CLI), None, None).cli,
        EngineStanding::Ended { .. }
    ));
}

#[test]
fn what_cannot_be_told_frees_no_sign_in_that_ended() {
    let unsure = PlaceSignIn {
        kind: Some(SignInKind::Unsure),
        ..ended(CLI)
    };
    let over = decided(unsure, None, None);
    assert!(matches!(over.cli, EngineStanding::Ended { .. }));
    assert_eq!(
        decided(keyed(SignInKind::Unsure), None, None).cli,
        EngineStanding::Ready { email: None }
    );
}

#[test]
fn claude_desktops_account_stands_as_it_does_beside_a_key() {
    let one = PlaceSignIn {
        kind: Some(SignInKind::Api),
        ..place(CliLogin::Stored, Some(DESK))
    };
    let found = decided(one.clone(), None, Some(DESK));
    assert_eq!(found.cli, EngineStanding::Ready { email: None });
    assert_eq!(found.desktop, ready(DESK));
    assert!(found.is_one_sign_in);
    let over = decided(
        PlaceSignIn {
            has_ended: true,
            ..one
        },
        None,
        Some(DESK),
    );
    assert_eq!(over.cli, EngineStanding::Ready { email: None });
    assert!(matches!(over.desktop, EngineStanding::Ended { .. }));
}

#[test]
fn a_sign_in_nobody_verified_hides_no_key() {
    let mut read = SignIns {
        cli: PlaceSignIn {
            kind: Some(SignInKind::Api),
            ..place(CliLogin::Stored, Some(DESK))
        },
        ..SignIns::default()
    };
    read.withhold_own(DESK);
    assert_eq!(read.cli.email, None);
    assert_eq!(read.engines().cli, EngineStanding::Ready { email: None });
    // Nor does what was read of it before stand for it, where Claude Code does not answer.
    let mut silent = SignIns {
        cli: ended(DESK),
        is_unanswered: true,
        ..SignIns::default()
    };
    silent.withhold_own(DESK);
    assert!(!silent.is_unanswered);
    assert_eq!(silent.engines().cli, EngineStanding::SignedOut);
}

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        home.write(".claude/.keep", "");
        home
    }

    fn write(&self, name: &str, contents: impl AsRef<[u8]>) {
        let path = self.0.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    fn json(&self, name: &str, value: &Value) {
        self.write(name, value.to_string());
    }

    /// `claude auth status --json` prints `status`.
    fn claude(&self, status: &Value) {
        self.claude_does(&format!("echo '{status}'"));
    }

    /// Whatever Claude Code is asked, it does `what`.
    fn claude_does(&self, what: &str) {
        self.write(".local/bin/claude", format!("#!/bin/sh\n{what}\n"));
        make_executable(&self.0.path().join(".local/bin/claude"));
    }

    /// Claude Desktop's installer left its stamp as `installed` in the home folder.
    fn read(&self) -> SignIns {
        self.read_with(&json!({}))
    }

    /// With `environment`, as Linux gives it to every program of the user's.
    fn read_with(&self, environment: &Value) -> SignIns {
        let text = self.run(
            "found = sign_ins(home, json.loads(sys.argv[2]), os.path.join(home, 'installed'))\n",
            &environment.to_string(),
        );
        assert!(!text.contains("127.0.0.1"), "nor an address: {text}");
        parse(&text).unwrap()
    }

    /// Which names the start files of a terminal's shell set, with zsh in Linux or without.
    fn shell_names(&self, has_zsh: bool) -> Vec<String> {
        let text = self.run(
            "found = sorted(names_in_shell_files(home, lambda shell: sys.argv[2] or None))\n",
            if has_zsh { "/bin/zsh" } else { "" },
        );
        serde_json::from_str(&text).unwrap()
    }

    fn run(&self, what: &str, told: &str) -> String {
        let program = format!(
            "{}{}import sys\nhome = sys.argv[1]\n{what}sys.stdout.write(json.dumps(found))\n",
            include_str!("identity.py"),
            include_str!("engines.py")
        );
        let output = cm_platform::std_child_output(
            Command::new("python3")
                .args(["-I", "-c", &program])
                .arg(self.0.path())
                .arg(told),
        )
        .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{errors}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            !text.contains("sk-ant") && !text.contains(KEY),
            "no token leaves Linux: {text}"
        );
        text
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn make_executable(_: &Path) {}

const KEY: &str = "made-up-key-of-a-gateway";

/// `~/.claude/settings.json` as people write it for a gateway.
fn gateway(name: &str) -> Value {
    json!({"env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:9", name: KEY}})
}

/// What the official 2.1.358 answers beside `method`; `source` is there for a key.
fn status(method: &str, source: Option<&str>) -> Value {
    let mut status = json!({
        "loggedIn": method != "none",
        "authMethod": method,
        "apiProvider": "firstParty",
        "analyticsDisabled": false,
        "consoleProfileSignInOffered": false,
    });
    if let Some(source) = source {
        status["apiKeySource"] = json!(source);
    }
    status
}

fn account(email: &str) -> Value {
    json!({
        "oauthAccount": {"emailAddress": email, "accountUuid": "x"},
        "projects": {},
        "hasCompletedOnboarding": true,
    })
}

fn login(refresh: &str, access: &str) -> Value {
    json!({"claudeAiOauth": {"accessToken": access, "refreshToken": refresh}})
}

/// The official 2.1.358 opens with them whatever it signs in with: `claude auth login` does not
/// go through them, and `/logout` takes them back.
#[test]
#[cfg(unix)]
fn says_when_claude_code_would_open_with_its_first_screens() {
    let home = Home::new();
    home.claude(&status("none", None));
    assert!(!home.read().is_before_first_start, "it cannot work yet");
    home.json(
        ".claude/settings.json",
        &json!({"env": {"ANTHROPIC_AUTH_TOKEN": KEY}}),
    );
    home.claude(&status("oauth_token", None));
    assert!(home.read().is_before_first_start, "no file at all");
    for (config, is_before) in [
        ("{}", true),
        (r#"{"hasCompletedOnboarding":false}"#, true),
        (r#"{"hasCompletedOnboarding":true}"#, false),
        ("not JSON", false),
    ] {
        home.write(".claude.json", config);
        assert_eq!(home.read().is_before_first_start, is_before, "{config}");
    }
    let home = Home::new();
    home.json(".claude/.credentials.json", &login("sk-ant-r", "sk-ant-a"));
    let mut signed_in = account(CLI);
    for (value, is_before) in [
        (json!(null), true),
        (json!(false), true),
        (json!(true), false),
    ] {
        signed_in["hasCompletedOnboarding"] = value;
        home.json(".claude.json", &signed_in);
        assert_eq!(home.read().is_before_first_start, is_before, "{signed_in}");
    }
}

#[test]
#[cfg(unix)]
fn reads_both_places_and_claude_desktops_record() {
    let home = Home::new();
    assert_eq!(home.read(), SignIns::default());
    home.json(
        ".local/state/claude-manager/desktop-account.json",
        &json!({"v": 1, "email": DESK, "at": 1}),
    );
    home.claude(&json!({"loggedIn": false}));
    assert_eq!(
        home.read(),
        SignIns {
            desktop: Some(DESK.to_owned()),
            ..SignIns::default()
        }
    );
    home.json(".claude.json", &account(CLI));
    home.json(".claude/.credentials.json", &login("sk-ant-r", "sk-ant-a"));
    home.json(".claude-desktop/.claude.json", &account(DESK));
    home.json(
        ".claude-desktop/.credentials.json",
        &login("sk-ant-r", "sk-ant-a"),
    );
    assert_eq!(
        home.read(),
        SignIns {
            cli: place(CliLogin::Stored, Some(CLI)),
            second: Some(place(CliLogin::Stored, Some(DESK))),
            desktop: Some(DESK.to_owned()),
            ..SignIns::default()
        }
    );
    home.json(".claude-desktop/.credentials.json", &login("", ""));
    assert_eq!(home.read().second, Some(ended(DESK)));
    // Signed out in the second place: the file stays, for its MCP servers' own sign-ins.
    home.json(
        ".claude-desktop/.credentials.json",
        &json!({"mcpOAuth": {}}),
    );
    assert_eq!(home.read().second, Some(place(CliLogin::None, Some(DESK))));
}

#[test]
#[cfg(unix)]
fn a_key_is_the_clis_and_a_copy_is_claude_desktops() {
    let home = Home::new();
    home.json(".claude.json", &account(DESK));
    home.claude(&json!({"loggedIn": true, "authMethod": "api_key"}));
    let keyed = home.read();
    assert_eq!(keyed.cli.login, CliLogin::Configured);
    assert_eq!(keyed.cli.kind, Some(SignInKind::Api));
    assert_eq!(keyed.desktop, None);
    home.claude(&json!({"loggedIn": false}));
    let copied = home.read();
    assert_eq!(copied.cli.login, CliLogin::None);
    assert_eq!(copied.desktop.as_deref(), Some(DESK));
}

#[test]
#[cfg(unix)]
fn a_claude_desktop_that_names_nobody_works_with_an_api_or_cannot_be_told() {
    let home = Home::new();
    let known = || {
        let read = home.read();
        assert_eq!(read.engines().desktop, EngineStanding::SignedOut);
        (read.desktop_uses_api, read.has_desktop)
    };
    assert_eq!(known(), (false, false), "never opened here");
    home.write("installed", "checked=1\n");
    assert_eq!(known(), (false, true));
    let api = ".local/state/claude-manager/desktop-api.json";
    home.write(api, "{");
    assert_eq!(known(), (false, true), "half a record says nothing");
    home.json(api, &json!({"v": 1, "at": 1}));
    assert_eq!(known(), (true, true));
    // An account it named, before or since, is what counts.
    home.json(
        ".local/state/claude-manager/desktop-account.json",
        &json!({"v": 1, "email": DESK, "at": 1}),
    );
    home.claude(&json!({"loggedIn": false}));
    let read = home.read();
    assert_eq!(read.desktop.as_deref(), Some(DESK));
    assert!(!read.desktop_uses_api && !read.has_desktop);
}

#[test]
#[cfg(unix)]
fn a_link_or_a_folder_in_a_files_place_says_nothing() {
    let home = Home::new();
    home.json("elsewhere.json", &account(DESK));
    home.json(".claude-desktop/.credentials.json", &login("r", "a"));
    std::os::unix::fs::symlink(
        home.0.path().join("elsewhere.json"),
        home.0.path().join(".claude-desktop/.claude.json"),
    )
    .unwrap();
    assert_eq!(home.read().second.unwrap().email, None);
}

const ACME: &str = "11111111-1111-4111-8111-111111111111";

#[test]
#[cfg(unix)]
fn reads_the_organization_beside_the_address() {
    let home = Home::new();
    let mut signed_in = account(CLI);
    signed_in["oauthAccount"]["organizationUuid"] = json!(ACME);
    signed_in["oauthAccount"]["organizationName"] = json!("Acme");
    home.json(".claude.json", &signed_in);
    home.json(".claude/.credentials.json", &login("sk-ant-r", "sk-ant-a"));
    let organization = home.read().cli.organization.unwrap();
    assert_eq!(organization.id.to_string(), ACME);
    assert_eq!(organization.name.as_deref(), Some("Acme"));
    signed_in["oauthAccount"]["organizationName"] = json!("x".repeat(201));
    home.json(".claude.json", &signed_in);
    assert_eq!(home.read().cli.organization.unwrap().name, None);
    signed_in["oauthAccount"]["organizationUuid"] = json!("not an id");
    home.json(".claude.json", &signed_in);
    assert_eq!(home.read().cli.organization, None);
}

#[test]
fn takes_an_organization_only_with_an_address_and_a_real_id() {
    let with = |email: &str, id: &str, name: &str| {
        parse(
            &json!({"cli": {
                "login": "stored", "email": email, "ended": false,
                "organization": {"id": id, "name": name},
            }})
            .to_string(),
        )
        .unwrap()
        .cli
        .organization
    };
    let found = with(CLI, ACME, " Acme ").unwrap();
    assert_eq!(found.name.as_deref(), Some("Acme"));
    assert_eq!(with("not an address", ACME, "Acme"), None);
    assert_eq!(with(CLI, "1111", "Acme"), None);
    assert_eq!(with(CLI, ACME, "two\nlines").unwrap().name, None);
}

/// Signed in to nothing before; the answers as the official program gives them.
#[test]
#[cfg(unix)]
fn tells_an_api_a_long_lived_token_and_what_it_cannot_tell_apart() {
    let key = |name: &str| status("api_key", Some(name));
    let api = Some(SignInKind::Api);
    let none = json!({});
    for (what, settings, environment, answer, expected) in [
        (
            "a gateway's token in the settings",
            gateway("ANTHROPIC_AUTH_TOKEN"),
            none.clone(),
            status("oauth_token", None),
            api,
        ),
        (
            "a gateway's key in the settings",
            gateway("ANTHROPIC_API_KEY"),
            none.clone(),
            key("ANTHROPIC_API_KEY"),
            api,
        ),
        (
            "a program that gives the key",
            json!({"apiKeyHelper": "/home/me/key.sh"}),
            none.clone(),
            status("api_key_helper", Some("apiKeyHelper")),
            api,
        ),
        (
            "a gateway's token in the environment",
            none.clone(),
            json!({"ANTHROPIC_AUTH_TOKEN": KEY}),
            status("oauth_token", None),
            api,
        ),
        (
            "a key in the environment",
            none.clone(),
            json!({"ANTHROPIC_API_KEY": KEY}),
            key("ANTHROPIC_API_KEY"),
            api,
        ),
        (
            "a key made by signing in to the Console",
            none.clone(),
            none.clone(),
            key("/login managed key"),
            api,
        ),
        (
            "a cloud",
            json!({"env": {"CLAUDE_CODE_USE_BEDROCK": "1"}}),
            none.clone(),
            status("third_party", None),
            api,
        ),
        (
            "a long-lived token",
            json!({"env": {"CLAUDE_CODE_OAUTH_TOKEN": KEY}}),
            none.clone(),
            status("oauth_token", None),
            Some(SignInKind::Token),
        ),
        (
            "a gateway's token comes before a long-lived one",
            gateway("ANTHROPIC_AUTH_TOKEN"),
            json!({"CLAUDE_CODE_OAUTH_TOKEN": KEY}),
            status("oauth_token", None),
            api,
        ),
        (
            "a token that is set where nobody looks",
            none.clone(),
            none.clone(),
            status("oauth_token", None),
            Some(SignInKind::Unsure),
        ),
        (
            "a way of a later version",
            none.clone(),
            none.clone(),
            status("passkey", None),
            Some(SignInKind::Unsure),
        ),
        (
            "a gateway without a key",
            json!({"env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:9"}}),
            none.clone(),
            status("none", None),
            None,
        ),
        (
            "a name that is set to nothing",
            json!({"env": {"ANTHROPIC_AUTH_TOKEN": ""}}),
            none.clone(),
            status("none", None),
            None,
        ),
    ] {
        let home = Home::new();
        home.json(".claude.json", &json!({"projects": {}}));
        home.json(".claude/settings.json", &settings);
        home.claude(&answer);
        let read = home.read_with(&environment);
        assert_eq!(read.cli.kind, expected, "{what}");
        let is_ready = matches!(read.engines().cli, EngineStanding::Ready { email: None });
        assert_eq!(is_ready, expected.is_some(), "{what}");
    }
}

#[test]
#[cfg(unix)]
fn a_gateway_comes_before_the_account_even_once_that_ended() {
    let home = Home::new();
    home.json(".claude.json", &account(CLI));
    home.claude(&status("oauth_token", None));
    let nobody = EngineStanding::Ready { email: None };
    for (stored, without) in [
        (login("sk-ant-r", "sk-ant-a"), ready(CLI)),
        (
            login("", ""),
            EngineStanding::Ended {
                email: Some(CLI.to_owned()),
            },
        ),
    ] {
        home.json(".claude/.credentials.json", &stored);
        home.json(".claude/settings.json", &gateway("ANTHROPIC_AUTH_TOKEN"));
        let read = home.read();
        assert_eq!(read.cli.kind, Some(SignInKind::Api));
        assert_eq!(read.engines().cli, nobody);
        // Taken away again; nothing that is set means that nobody has to ask Claude Code.
        for settings in [
            json!({}),
            json!({"env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:9"}}),
            json!({"env": {"ANTHROPIC_AUTH_TOKEN": ""}}),
        ] {
            home.json(".claude/settings.json", &settings);
            let read = home.read();
            assert_eq!(read.cli.kind, None, "{settings}");
            assert_eq!(read.engines().cli, without, "{settings}");
        }
    }
}

/// Nobody can tell then whether an account's sign-in matters that ended, or that is not there.
#[test]
#[cfg(unix)]
fn an_answer_that_did_not_come_is_told_apart_from_nothing() {
    let end = &KEY[KEY.len() - 20..];
    let none = json!({});
    let refused = json!({"rejected": [end]});
    let key = gateway("ANTHROPIC_API_KEY");
    let program = json!({"apiKeyHelper": "/home/me/key.sh"});
    let cloud = |value: &str| json!({"env": {"CLAUDE_CODE_USE_BEDROCK": value}});
    let home = Home::new();
    home.claude_does("exit 1");
    for (settings, answers, matters_once_ended, matters_before) in [
        (none.clone(), none.clone(), false, false),
        (gateway("ANTHROPIC_AUTH_TOKEN"), none.clone(), true, true),
        (gateway("CLAUDE_CODE_OAUTH_TOKEN"), none.clone(), true, true),
        (program, none.clone(), true, true),
        (cloud("1"), none.clone(), true, true),
        (cloud("0"), none.clone(), false, false),
        (key.clone(), json!({"approved": [end]}), true, true),
        // It would work with the sign-in while that is good, or ask.
        (key.clone(), none.clone(), true, false),
        (key.clone(), refused.clone(), false, false),
    ] {
        let what = format!("{settings} {answers}");
        let mut config = account(CLI);
        config["customApiKeyResponses"] = answers;
        home.json(".claude.json", &config);
        home.json(".claude/settings.json", &settings);
        for (stored, has_ended, is_unanswered) in [
            (login("", ""), true, matters_once_ended),
            (login("sk-ant-r", "sk-ant-a"), false, matters_before),
        ] {
            home.json(".claude/.credentials.json", &stored);
            let read = home.read();
            assert_eq!(read.is_unanswered, is_unanswered, "{what} {has_ended}");
            assert_eq!(
                (read.cli.kind, read.cli.has_ended),
                (None, has_ended),
                "{what}"
            );
        }
    }
    home.json(".claude/.credentials.json", &login("", ""));
    assert_eq!(home.read().cli.key, Some(KeyAnswer::Refused));

    home.json(".claude/settings.json", &gateway("ANTHROPIC_AUTH_TOKEN"));
    // It answered, though nobody understands it, or it is not there at all.
    home.claude(&json!([]));
    assert!(!home.read().is_unanswered);
    std::fs::remove_file(home.0.path().join(".local/bin/claude")).unwrap();
    assert!(!home.read().is_unanswered);

    // Nothing is stored: only Claude Code can say that there is nothing else either.
    let home = Home::new();
    home.json(".claude.json", &json!({"projects": {}}));
    home.claude(&status("none", None));
    assert!(!home.read().is_unanswered);
    home.claude_does("exit 1");
    let read = home.read();
    assert!(read.is_unanswered);
    assert_eq!(read.cli.kind, Some(SignInKind::Unsure));
}

#[test]
#[cfg(unix)]
fn nobody_waits_long_for_an_answer() {
    let home = Home::new();
    home.json(".claude.json", &account(CLI));
    home.json(".claude/.credentials.json", &login("", ""));
    home.json(".claude/settings.json", &gateway("ANTHROPIC_AUTH_TOKEN"));
    home.claude_does("exec sleep 60");
    let text = home.run(
        "STATUS_SECONDS = 0.2\nfound = sign_ins(home, {}, os.path.join(home, 'installed'))\n",
        "",
    );
    let read = parse(&text).unwrap();
    assert!(read.is_unanswered && read.cli.has_ended);
}

/// As the official 2.1.358 takes them: it makes text of what is not, and a switch is on only with
/// one of four words.
#[test]
#[cfg(unix)]
fn a_setting_counts_as_claude_code_takes_it() {
    let home = Home::new();
    home.json(".claude.json", &account(CLI));
    home.json(".claude/.credentials.json", &login("", ""));
    let api = Some(SignInKind::Api);
    for (name, answer, values, expected) in [
        (
            "CLAUDE_CODE_USE_BEDROCK",
            status("third_party", None),
            json!(["1", "true", " Yes ", "ON", 1, true]),
            api,
        ),
        (
            "CLAUDE_CODE_USE_BEDROCK",
            status("third_party", None),
            json!(["0", "false", "no", "off", "", "2", 0, false, null]),
            None,
        ),
        (
            "ANTHROPIC_AUTH_TOKEN",
            status("oauth_token", None),
            json!(["made-up", "0", 12345, true]),
            api,
        ),
        (
            "ANTHROPIC_AUTH_TOKEN",
            status("oauth_token", None),
            json!(["", "  "]),
            None,
        ),
    ] {
        home.claude(&answer);
        for value in values.as_array().unwrap() {
            home.json(".claude/settings.json", &json!({"env": {name: value}}));
            assert_eq!(home.read().cli.kind, expected, "{name} {value}");
        }
    }
    // Saved by an editor that begins a file with a byte order mark.
    home.write(
        ".claude/settings.json",
        format!("\u{feff}{}", gateway("ANTHROPIC_AUTH_TOKEN")),
    );
    assert_eq!(home.read().cli.kind, api);
}

/// Claude Code asks whether to work with a key it finds, and minds the answer; `auth status` counts
/// the key either way. Once the sign-in ended it asks as where nobody ever signed in.
#[test]
#[cfg(unix)]
fn a_key_counts_until_the_person_said_no_to_it() {
    let end = &KEY[KEY.len() - 20..];
    let (api, token) = (Some(SignInKind::Api), Some(SignInKind::Token));
    let (unasked, refused) = (Some(KeyAnswer::Unasked), Some(KeyAnswer::Refused));
    let spaced = format!(" {KEY}\t");
    let set = |values: Value| json!({"env": values});
    let key = set(json!({"ANTHROPIC_API_KEY": KEY}));
    for (what, settings, answers, kind, answer) in [
        ("not asked", key.clone(), json!({}), api, unasked),
        ("no", key.clone(), json!({"rejected": [end]}), None, refused),
        ("yes", key.clone(), json!({"approved": [end]}), api, None),
        (
            "yes to another",
            key,
            json!({"approved": ["another-key's-end"]}),
            api,
            unasked,
        ),
        (
            "yes, with blanks around the key",
            set(json!({"ANTHROPIC_API_KEY": spaced})),
            json!({"approved": [end]}),
            api,
            None,
        ),
        (
            "a blank key, which nobody is asked about",
            set(json!({"ANTHROPIC_API_KEY": "  "})),
            json!({}),
            None,
            None,
        ),
        (
            "no, and a long-lived token beside it",
            set(json!({"ANTHROPIC_API_KEY": KEY, "CLAUDE_CODE_OAUTH_TOKEN": KEY})),
            json!({"rejected": [end]}),
            token,
            refused,
        ),
        (
            "no, and a program that gives a key",
            json!({"env": {"ANTHROPIC_API_KEY": KEY}, "apiKeyHelper": "/home/me/key.sh"}),
            json!({"rejected": [end]}),
            api,
            refused,
        ),
    ] {
        for has_ended in [true, false] {
            let home = Home::new();
            home.claude(&status("api_key", Some("ANTHROPIC_API_KEY")));
            home.json(".claude/settings.json", &settings);
            let mut config = json!({"projects": {}});
            if has_ended {
                config = account(CLI);
                home.json(".claude/.credentials.json", &login("", ""));
            }
            config["customApiKeyResponses"] = answers.clone();
            home.json(".claude.json", &config);
            let mut read = home.read();
            let what = format!("{what}, ended: {has_ended}");
            assert_eq!((read.cli.kind, read.cli.key), (kind, answer), "{what}");
            let without = if has_ended {
                EngineStanding::Ended {
                    email: Some(CLI.to_owned()),
                }
            } else {
                EngineStanding::SignedOut
            };
            let expected = match kind {
                Some(_) => EngineStanding::Ready { email: None },
                None => without,
            };
            assert_eq!(read.engines().cli, expected, "{what}");
            // Neither is of the account whose name is withheld.
            read.withhold_own(DESK);
            assert_eq!((read.cli.kind, read.cli.key), (kind, answer), "{what}");
        }
    }
}

/// It asks there too, and with a No goes on with the sign-in: whose it works with is not known yet.
#[test]
#[cfg(unix)]
fn a_key_nobody_was_asked_about_changes_nothing_beside_a_sign_in_that_works() {
    let end = &KEY[KEY.len() - 20..];
    let home = Home::new();
    home.claude(&status("api_key", Some("ANTHROPIC_API_KEY")));
    home.json(".claude/settings.json", &gateway("ANTHROPIC_API_KEY"));
    home.json(".claude/.credentials.json", &login("sk-ant-r", "sk-ant-a"));
    for (answers, kind) in [
        (json!({}), None),
        (json!({"rejected": [end]}), None),
        (json!({"approved": [end]}), Some(SignInKind::Api)),
    ] {
        let mut config = account(CLI);
        config["customApiKeyResponses"] = answers.clone();
        home.json(".claude.json", &config);
        let read = home.read();
        assert_eq!(read.cli.kind, kind, "{answers}");
        assert_ne!(read.cli.key, Some(KeyAnswer::Unasked), "{answers}");
        let expected = kind.map_or_else(|| ready(CLI), |_| EngineStanding::Ready { email: None });
        assert_eq!(read.engines().cli, expected, "{answers}");
    }
}

#[test]
#[cfg(unix)]
fn an_account_or_an_answer_that_does_not_come_frees_no_sign_in() {
    let home = Home::new();
    home.json(".claude.json", &account(CLI));
    home.json(".claude/.credentials.json", &login("", ""));
    home.json(".claude/settings.json", &gateway("ANTHROPIC_AUTH_TOKEN"));
    // No Claude Code to ask.
    assert_eq!(home.read().cli.kind, None);
    for answer in [
        json!([]),
        status("claude.ai", None),
        status("passkey", None),
    ] {
        home.claude(&answer);
        let read = home.read();
        assert_eq!(read.cli.kind, None, "{answer}");
        assert!(matches!(read.engines().cli, EngineStanding::Ended { .. }));
    }
}

#[test]
#[cfg(unix)]
fn a_key_only_a_terminal_sees_is_told_and_counts_for_nothing() {
    let home = Home::new();
    home.claude(&status("none", None));
    home.write(
        ".bashrc",
        format!(
            "export ANTHROPIC_BASE_URL=http://127.0.0.1:9\nexport ANTHROPIC_AUTH_TOKEN={KEY}\n"
        ),
    );
    let read = home.read();
    assert_eq!(read.terminal, Some(SignInKind::Api));
    assert_eq!(read.engines().cli, EngineStanding::SignedOut);
    // In the settings as well: conversations have it.
    home.json(".claude/settings.json", &gateway("ANTHROPIC_AUTH_TOKEN"));
    home.claude(&status("oauth_token", None));
    let read = home.read();
    assert_eq!(
        (read.terminal, read.cli.kind),
        (None, Some(SignInKind::Api))
    );
}

#[test]
#[cfg(unix)]
fn the_start_files_of_a_shell_are_read_and_never_run() {
    let home = Home::new();
    let names = |file: &str, text: &str| {
        home.write(file, text);
        let found = home.shell_names(true);
        home.write(file, "");
        found
    };
    let token = ["ANTHROPIC_AUTH_TOKEN"];
    for text in [
        "export ANTHROPIC_AUTH_TOKEN=made-up",
        "ANTHROPIC_AUTH_TOKEN='made up' # of the gateway",
        "  export ANTHROPIC_BASE_URL=x ANTHROPIC_AUTH_TOKEN=\"made-up\"",
        "alias claude='ANTHROPIC_AUTH_TOKEN=made-up claude'",
        "[ -f x ] && export ANTHROPIC_AUTH_TOKEN=made-up",
        "export ANTHROPIC_AUTH_TOKEN=$(touch ran)",
        "export ANTHROPIC_AUTH_TOKEN=\"$MY_TOKEN\"",
        "export ANTHROPIC_AUTH_TOKEN=\"${ANTHROPIC_AUTH_TOKEN:-made-up}\"",
        "export \"ANTHROPIC_AUTH_TOKEN=made-up\"",
        "declare -x ANTHROPIC_AUTH_TOKEN=made-up",
        "unset ANTHROPIC_AUTH_TOKEN\nexport ANTHROPIC_AUTH_TOKEN=made-up",
        "export ANTHROPIC_AUTH_TOKEN=made-up\nexport ANTHROPIC_AUTH_TOKEN=\"$ANTHROPIC_AUTH_TOKEN\"",
        // Whether this one is ever run cannot be told.
        "export ANTHROPIC_AUTH_TOKEN=made-up\nplain() { unset ANTHROPIC_AUTH_TOKEN; }",
        "export ANTHROPIC_AUTH_TOKEN=made-up\n[ -f x ] && unset ANTHROPIC_AUTH_TOKEN",
    ] {
        assert_eq!(names(".bashrc", text), token, "{text}");
    }
    for text in [
        "# export ANTHROPIC_AUTH_TOKEN=made-up",
        "echo hello # ANTHROPIC_AUTH_TOKEN=made-up",
        "export ANTHROPIC_AUTH_TOKEN=",
        "export ANTHROPIC_AUTH_TOKEN=\"\"",
        "export MY_ANTHROPIC_AUTH_TOKEN=made-up",
        "export ANTHROPIC_AUTH_TOKEN=made-up\nexport ANTHROPIC_AUTH_TOKEN=''",
        "export ANTHROPIC_BASE_URL=http://127.0.0.1:9",
        "export ANTHROPIC_AUTH_TOKEN=made-up\nunset ANTHROPIC_AUTH_TOKEN",
        "export ANTHROPIC_AUTH_TOKEN=made-up; unset -v MY_NAME ANTHROPIC_AUTH_TOKEN",
        "export ANTHROPIC_AUTH_TOKEN=$ANTHROPIC_AUTH_TOKEN",
        "export ANTHROPIC_AUTH_TOKEN=\"$ANTHROPIC_AUTH_TOKEN\"",
        "export ANTHROPIC_AUTH_TOKEN=\"${ANTHROPIC_AUTH_TOKEN:-}\"",
        "echo \"set ANTHROPIC_AUTH_TOKEN=made-up in the settings\"",
        "echo 'ANTHROPIC_AUTH_TOKEN=made-up'",
        "export CLAUDE_CODE_USE_BEDROCK=0",
        "export CLAUDE_CODE_USE_VERTEX=false CLAUDE_CODE_USE_FOUNDRY='no'",
        "CLAUDE_CODE_USE_BEDROCK=Off",
    ] {
        assert!(names(".bashrc", text).is_empty(), "{text}");
    }
    for on in ["1", "true", "\"YES\"", "$MY_CLOUD"] {
        assert_eq!(
            names(".bashrc", &format!("export CLAUDE_CODE_USE_BEDROCK={on}")),
            ["CLAUDE_CODE_USE_BEDROCK"],
            "{on}"
        );
    }
    for file in [".profile", ".bash_profile", ".zshenv", ".zshrc"] {
        assert_eq!(names(file, "ANTHROPIC_AUTH_TOKEN=x"), token, "{file}");
    }
    home.write(".zshrc", "export ANTHROPIC_AUTH_TOKEN=x");
    assert!(home.shell_names(false).is_empty(), "nobody has zsh here");
    home.write(".zshrc", "");
    home.write(
        ".bashrc",
        format!("ANTHROPIC_AUTH_TOKEN=x\n{}", "#".repeat(1 << 20)),
    );
    assert!(home.shell_names(true).is_empty(), "too long to be one");
    assert!(!home.0.path().join("ran").exists());
}
