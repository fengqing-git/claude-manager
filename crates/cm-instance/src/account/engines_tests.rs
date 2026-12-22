use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use super::*;

const CLI: &str = "cli@example.com";
const DESK: &str = "desk@example.com";

fn place(login: CliLogin, email: Option<&str>) -> PlaceSignIn {
    PlaceSignIn {
        login,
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
        let path = self.0.path().join(".local/bin/claude");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("#!/bin/sh\necho '{status}'\n")).unwrap();
        make_executable(&path);
    }

    /// Claude Desktop's installer left its stamp as `installed` in the home folder.
    fn read(&self) -> SignIns {
        let program = format!(
            "{}{}import sys\nhome = sys.argv[1]\n\
             found = sign_ins(home, {{}}, os.path.join(home, 'installed'))\n\
             sys.stdout.write(json.dumps(found))\n",
            include_str!("identity.py"),
            include_str!("engines.py")
        );
        let output = cm_platform::std_child_output(
            Command::new("python3")
                .arg("-I")
                .arg("-c")
                .arg(program)
                .arg(self.0.path()),
        )
        .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{errors}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(!text.contains("sk-ant"), "no token leaves Linux: {text}");
        parse(&text).unwrap()
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn make_executable(_: &Path) {}

fn account(email: &str) -> Value {
    json!({"oauthAccount": {"emailAddress": email, "accountUuid": "x"}, "projects": {}})
}

fn login(refresh: &str, access: &str) -> Value {
    json!({"claudeAiOauth": {"accessToken": access, "refreshToken": refresh}})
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
