use std::path::Path;
use std::process::Command;

use serde_json::json;

use super::*;

fn plan(name: Option<&str>, seat_tier: Option<&str>, billing_type: Option<&str>) -> ClaudePlan {
    ClaudePlan {
        name: name.map(str::to_owned),
        seat_tier: seat_tier.map(str::to_owned),
        billing_type: billing_type.map(str::to_owned),
        rate_tier: None,
    }
}

fn answer(fields: &serde_json::Value) -> Option<SignedInAccount> {
    parse(&format!("{fields}\n"))
}

#[test]
fn accepts_only_a_single_plausible_address() {
    let signed_in = answer(&json!({"emailAddress": "someone@example.com"})).unwrap();
    assert_eq!(signed_in.email, "someone@example.com");
    for address in [
        "",
        "not-an-address",
        "a@b",
        "two@example.com\nlines@example.com",
        "a@b@example.com",
        "spa ce@example.com",
        "@example.com",
        "bell\u{7}@example.com",
    ] {
        assert_eq!(
            answer(&json!({"emailAddress": address})),
            None,
            "{address:?}"
        );
    }
    let long = format!("{}@example.com", "a".repeat(MAX_EMAIL_LEN));
    assert_eq!(answer(&json!({"emailAddress": long})), None);
    for output in ["", "\n", "someone@example.com\n", "[]", "{", "{}"] {
        assert_eq!(parse(output), None, "{output:?}");
    }
    assert_eq!(answer(&json!({"emailAddress": 7})), None);
}

/// The address is shown beside a sign-in, where one that reads like another must not pass for it.
#[test]
fn refuses_an_address_with_characters_nobody_sees() {
    for hidden in [
        '\u{200B}', '\u{200D}', '\u{200F}', '\u{202E}', '\u{2060}', '\u{2066}', '\u{FEFF}',
    ] {
        for address in [
            format!("some{hidden}one@example.com"),
            format!("someone@exam{hidden}ple.com"),
            format!("{hidden}someone@example.com"),
            format!("someone@example.com{hidden}"),
        ] {
            assert_eq!(
                answer(&json!({"emailAddress": address})),
                None,
                "{address:?}"
            );
        }
    }
    for address in ["josé@example.com", "名前@例え.example.com"] {
        let signed_in = answer(&json!({"emailAddress": address})).unwrap();
        assert_eq!(signed_in.email, address);
    }
}

#[test]
fn reads_the_plan_beside_the_address() {
    let signed_in = answer(&json!({
        "emailAddress": "seat@example.com",
        "planDisplayName": "Team",
        "seatTier": "team_premium",
        "billingType": "stripe_subscription",
    }))
    .unwrap();
    assert_eq!(
        signed_in,
        SignedInAccount {
            email: "seat@example.com".into(),
            is_from_desktop: false,
            desktop: None,
            plan: plan(
                Some("Team"),
                Some("team_premium"),
                Some("stripe_subscription")
            ),
            claude_version: None,
            has_login_ended: false,
            is_unanswered: false,
        }
    );
    assert!(!signed_in.plan.is_empty());
}

#[test]
fn names_the_plan_from_the_organization_type_current_versions_record() {
    let name = |account: serde_json::Value| answer(&account).unwrap().plan.name;
    let base = |extra: serde_json::Value| {
        let mut account = json!({"emailAddress": "seat@example.com"});
        account
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        account
    };
    assert_eq!(
        name(base(json!({"organizationType": "claude_pro"}))),
        Some("Pro".into())
    );
    assert_eq!(
        name(base(
            json!({"organizationType": "claude_max", "organizationRateLimitTier": "default_claude_max_20x"})
        )),
        Some("Max 20x".into())
    );
    assert_eq!(
        name(base(
            json!({"organizationType": "claude_max", "userRateLimitTier": "default_claude_max_5x"})
        )),
        Some("Max 5x".into())
    );
    assert_eq!(
        name(base(json!({"organizationType": "claude_max"}))),
        Some("Max".into())
    );
    assert_eq!(
        name(base(
            json!({"organizationType": "claude_team", "seatTier": "team_premium"})
        )),
        Some("Team".into())
    );
    assert_eq!(
        name(base(json!({"organizationType": "claude_enterprise"}))),
        Some("Enterprise".into())
    );
    assert_eq!(
        name(base(json!({"organizationType": "something_new"}))),
        Some("something_new".into())
    );
    // A display name, where a version records one, wins.
    assert_eq!(
        name(base(
            json!({"planDisplayName": "Team", "organizationType": "claude_pro"})
        )),
        Some("Team".into())
    );
    assert_eq!(name(base(json!({"organizationType": 7}))), None);
}

#[test]
fn the_script_reads_the_plan_as_claude_code_records_it_now() {
    let folder = tempfile::tempdir().unwrap();
    let printed = run_script(
        folder.path(),
        &claude_json(&json!({
            "accountUuid": "0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90",
            "billingType": "google_play_subscription",
            "displayName": "someone",
            "emailAddress": "seat@example.com",
            "organizationRateLimitTier": "default_claude_ai",
            "organizationRole": "admin",
            "organizationType": "claude_pro",
            "seatTier": null,
            "workspaceRole": null,
        })),
    );
    assert_eq!(
        parse(&printed).unwrap().plan,
        ClaudePlan {
            rate_tier: Some("default_claude_ai".into()),
            ..plan(Some("Pro"), None, Some("google_play_subscription"))
        }
    );
}

#[test]
fn reads_the_usage_tier_the_user_has_else_the_organization() {
    let rate_tier = |account: serde_json::Value| answer(&account).unwrap().plan.rate_tier;
    assert_eq!(
        rate_tier(json!({
            "emailAddress": "seat@example.com",
            "organizationRateLimitTier": "default_claude_max_5x",
            "userRateLimitTier": "default_claude_max_20x",
        })),
        Some("default_claude_max_20x".into())
    );
    let only_organization = answer(&json!({
        "emailAddress": "seat@example.com",
        "organizationRateLimitTier": " default_claude_max_5x\u{200B}",
    }))
    .unwrap();
    assert_eq!(
        only_organization.plan,
        ClaudePlan {
            rate_tier: Some("default_claude_max_5x".into()),
            ..ClaudePlan::default()
        }
    );
    assert!(!only_organization.plan.is_empty(), "a tier alone is a plan");
    for unusable in [
        json!(" \u{FEFF} "),
        json!("t".repeat(MAX_RATE_TIER + 1)),
        json!(5),
    ] {
        assert_eq!(
            rate_tier(json!({
                "emailAddress": "seat@example.com",
                "organizationRateLimitTier": "default_claude_max_5x",
                "userRateLimitTier": unusable,
            })),
            Some("default_claude_max_5x".into()),
            "{unusable}"
        );
    }
    assert_eq!(
        rate_tier(json!({
            "emailAddress": "seat@example.com",
            "userRateLimitTier": "t".repeat(MAX_RATE_TIER),
        }))
        .map(|tier| tier.len()),
        Some(MAX_RATE_TIER)
    );
    assert_eq!(rate_tier(json!({"emailAddress": "seat@example.com"})), None);
}

#[test]
fn a_file_from_before_the_plan_fields_has_no_plan() {
    let signed_in = answer(&json!({"emailAddress": "seat@example.com"})).unwrap();
    assert_eq!(signed_in.plan, ClaudePlan::default());
    assert!(signed_in.plan.is_empty());
}

#[test]
fn values_that_are_not_short_strings_are_left_out() {
    let signed_in = answer(&json!({
        "emailAddress": "seat@example.com",
        "planDisplayName": 5,
        "seatTier": {"tier": "team_premium"},
        "billingType": null,
    }))
    .unwrap();
    assert_eq!(signed_in.plan, ClaudePlan::default());

    let at_most = answer(&json!({
        "emailAddress": "seat@example.com",
        "planDisplayName": "n".repeat(MAX_PLAN_NAME),
        "seatTier": "t".repeat(MAX_SEAT_TIER + 1),
        "billingType": "b".repeat(MAX_BILLING_TYPE),
    }))
    .unwrap();
    assert_eq!(
        at_most.plan.name.as_deref().map(str::len),
        Some(MAX_PLAN_NAME)
    );
    assert_eq!(at_most.plan.seat_tier, None, "too long for the server");
    assert_eq!(
        at_most.plan.billing_type.as_deref().map(str::len),
        Some(MAX_BILLING_TYPE)
    );
    let wide = answer(&json!({
        "emailAddress": "seat@example.com",
        "planDisplayName": "專".repeat(MAX_PLAN_NAME),
    }))
    .unwrap();
    assert_eq!(
        wide.plan.name.map(|name| name.chars().count()),
        Some(MAX_PLAN_NAME),
        "counted in characters, not bytes"
    );
}

#[test]
fn plan_values_lose_hidden_characters_and_blank_ones_go() {
    let signed_in = answer(&json!({
        "emailAddress": "seat@example.com",
        "planDisplayName": "  \u{202E}Team\u{200B}\u{7} ",
        "seatTier": " \t\u{FEFF} ",
        "billingType": "",
    }))
    .unwrap();
    assert_eq!(signed_in.plan, plan(Some("Team"), None, None));
}

/// The Python program inside [`SCRIPT`].
fn program() -> &'static str {
    let (_, after) = SCRIPT.split_once("-c '").unwrap();
    let (program, _) = after
        .rsplit_once("' \"$file\" \"$version\" \"$credentials\" \"$desktop\"")
        .unwrap();
    program
}

/// What the script prints for a `~/.claude.json` holding `contents`.
fn run_script(folder: &Path, contents: &[u8]) -> String {
    run_script_with(folder, contents, "")
}

/// The same, with `version` as `claude --version` printed it.
fn run_script_with(folder: &Path, contents: &[u8], version: &str) -> String {
    run_program(folder, contents, version, None)
}

/// The same, with `credentials` as Claude Code's `.credentials.json` beside it, if any.
fn run_program(
    folder: &Path,
    contents: &[u8],
    version: &str,
    credentials: Option<&serde_json::Value>,
) -> String {
    let file = folder.join(".claude.json");
    std::fs::write(&file, contents).unwrap();
    let stored = folder.join(".credentials.json");
    match credentials {
        Some(credentials) => std::fs::write(&stored, credentials.to_string()).unwrap(),
        None => {
            let _ = std::fs::remove_file(&stored);
        }
    }
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg(program())
            .arg(&file)
            .arg(version)
            .arg(&stored),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    assert!(output.stdout.len() <= MAX_OUTPUT, "{}", output.stdout.len());
    String::from_utf8(output.stdout).unwrap()
}

fn claude_json(account: &serde_json::Value) -> Vec<u8> {
    json!({
        "numStartups": 12,
        "projects": {"/home/user/app": {"allowedTools": []}},
        "oauthAccount": account,
    })
    .to_string()
    .into_bytes()
}

#[test]
fn the_script_prints_only_the_address_and_the_plan() {
    let folder = tempfile::tempdir().unwrap();
    let printed = run_script(
        folder.path(),
        &claude_json(&json!({
            "accountUuid": "0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90",
            "emailAddress": "seat@example.com",
            "organizationName": "Example Inc.",
            "planDisplayName": "Team",
            "seatTier": "team_standard",
            "billingType": "stripe_subscription",
            "userRateLimitTier": "default_claude_max_5x",
        })),
    );
    let fields: serde_json::Value = serde_json::from_str(&printed).unwrap();
    assert_eq!(
        fields,
        json!({
            "emailAddress": "seat@example.com",
            "planDisplayName": "Team",
            "seatTier": "team_standard",
            "billingType": "stripe_subscription",
            "userRateLimitTier": "default_claude_max_5x",
        })
    );
    assert_eq!(
        parse(&printed).unwrap().plan,
        ClaudePlan {
            rate_tier: Some("default_claude_max_5x".into()),
            ..plan(
                Some("Team"),
                Some("team_standard"),
                Some("stripe_subscription")
            )
        }
    );
}

#[test]
fn the_script_handles_old_odd_and_broken_files() {
    let folder = tempfile::tempdir().unwrap();
    let old = run_script(
        folder.path(),
        &claude_json(&json!({"emailAddress": "seat@example.com"})),
    );
    let signed_in = parse(&old).unwrap();
    assert_eq!(signed_in.email, "seat@example.com");
    assert!(signed_in.plan.is_empty());

    let odd = run_script(
        folder.path(),
        &claude_json(&json!({
            "emailAddress": "seat@example.com",
            "planDisplayName": ["Team"],
            "seatTier": 3,
            "billingType": null,
        })),
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&odd).unwrap(),
        json!({"emailAddress": "seat@example.com"})
    );

    let huge = "x".repeat(100_000);
    let long = run_script(
        folder.path(),
        &claude_json(&json!({
            "emailAddress": "seat@example.com",
            "planDisplayName": huge,
            "seatTier": "\u{7}".repeat(64),
            "billingType": "專".repeat(64),
        })),
    );
    let signed_in = parse(&long).expect("the address survives odd plan values");
    assert_eq!(signed_in.plan.name, None);
    assert_eq!(signed_in.plan.seat_tier, None);
    assert_eq!(signed_in.plan.billing_type, None, "64 > 32 characters");

    let unicode = run_script(
        folder.path(),
        &claude_json(&json!({"emailAddress": "seat@example.com", "planDisplayName": "團隊版"})),
    );
    assert_eq!(
        parse(&unicode).unwrap().plan.name.as_deref(),
        Some("團隊版")
    );

    for broken in [
        b"not json".as_slice(),
        b"[1, 2]",
        b"{\"oauthAccount\": \"seat@example.com\"}",
        b"{\"oauthAccount\": null}",
        b"{}",
    ] {
        let printed = run_script(folder.path(), broken);
        assert_eq!(printed, "{}\n", "{}", String::from_utf8_lossy(broken));
        assert_eq!(parse(&printed), None);
    }
}

#[test]
fn the_script_reads_only_those_files_as_the_user() {
    assert!(SCRIPT.contains(r#""$HOME/.claude.json""#));
    assert!(SCRIPT.contains(r#""$HOME/.claude/.credentials.json""#));
    assert!(SCRIPT.contains("oauthAccount"));
    for field in [
        "emailAddress",
        "planDisplayName",
        "seatTier",
        "billingType",
        "organizationRateLimitTier",
        "userRateLimitTier",
    ] {
        assert!(SCRIPT.contains(field), "{field}");
    }
    for never in ["sudo", "\"apiKey\"", "len(access", "len(login", "print("] {
        assert!(!SCRIPT.contains(never), "{never}");
    }
    assert!(
        !program().contains('\''),
        "the shell quotes the program in single quotes"
    );
}

#[test]
fn reads_the_first_word_of_the_cli_version() {
    let signed_in = answer(&json!({
        "emailAddress": "seat@example.com",
        "claudeVersion": "2.1.327 (Claude Code)",
    }))
    .unwrap();
    assert_eq!(signed_in.claude_version.as_deref(), Some("2.1.327"));
    for odd in ["", "   ", "\u{7}2.1.327", &"9".repeat(MAX_VERSION + 1)] {
        let signed_in =
            answer(&json!({"emailAddress": "seat@example.com", "claudeVersion": odd})).unwrap();
        assert_eq!(signed_in.claude_version, None, "{odd:?}");
    }
    assert_eq!(
        answer(&json!({"emailAddress": "seat@example.com", "claudeVersion": 2}))
            .unwrap()
            .claude_version,
        None
    );
}

#[test]
fn the_script_adds_the_cli_version_only_beside_a_sign_in() {
    let folder = tempfile::tempdir().unwrap();
    let signed_in = claude_json(&json!({"emailAddress": "seat@example.com"}));
    let printed = run_script_with(folder.path(), &signed_in, "2.1.327 (Claude Code)");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&printed).unwrap(),
        json!({"emailAddress": "seat@example.com", "claudeVersion": "2.1.327 (Claude Code)"})
    );
    assert_eq!(
        parse(&printed).unwrap().claude_version.as_deref(),
        Some("2.1.327")
    );
    let long = run_script_with(folder.path(), &signed_in, &"9".repeat(65));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&long).unwrap(),
        json!({"emailAddress": "seat@example.com"}),
        "too long to be a version"
    );
    let nobody = run_script_with(folder.path(), &claude_json(&json!({})), "2.1.327");
    assert_eq!(nobody.trim(), "{}");
}

/// Claude Code's `.credentials.json` with `login` as its `claudeAiOauth`.
fn credentials(login: serde_json::Value) -> serde_json::Value {
    json!({"claudeAiOauth": login})
}

/// Stand-ins for tokens: none of them may ever leave the script.
const ACCESS: &str = "stand-in-access-token";
const REFRESH: &str = "stand-in-refresh-token";

fn working_login() -> serde_json::Value {
    json!({
        "accessToken": ACCESS,
        "refreshToken": REFRESH,
        "expiresAt": 1_900_000_000_000_i64,
        "scopes": ["user:inference", "user:profile"],
        "subscriptionType": "team",
    })
}

#[test]
fn reads_an_ended_login_only_from_a_true_mark() {
    let ended = answer(&json!({"emailAddress": "seat@example.com", "loginEnded": true})).unwrap();
    assert!(ended.has_login_ended);
    assert_eq!(
        ended.email, "seat@example.com",
        "the account is still named"
    );
    for not_ended in [json!(false), json!("true"), json!(1), json!(null)] {
        let signed_in =
            answer(&json!({"emailAddress": "seat@example.com", "loginEnded": not_ended})).unwrap();
        assert!(!signed_in.has_login_ended, "{not_ended}");
    }
    assert!(
        !answer(&json!({"emailAddress": "seat@example.com"}))
            .unwrap()
            .has_login_ended,
        "an answer from before the mark is signed in"
    );
    assert_eq!(answer(&json!({"loginEnded": true})), None, "nobody named");
}

#[test]
fn without_an_answer_of_claude_code_no_login_has_ended() {
    let mut fields = json!({"emailAddress": "seat@example.com", "loginEnded": true});
    for (mark, is_unanswered) in [
        (json!(true), true),
        (json!(false), false),
        (json!(1), false),
    ] {
        fields["unanswered"] = mark;
        let read = answer(&fields).unwrap();
        assert_eq!(read.email, "seat@example.com");
        assert_eq!(
            (read.is_unanswered, read.has_login_ended),
            (is_unanswered, !is_unanswered)
        );
    }
    // Claude Code names nobody, and whether it works with a key is not known.
    let mut unsure = both(None, Some("configured"), DESKTOP);
    unsure["unanswered"] = json!(true);
    let named = answer(&unsure).unwrap();
    assert_eq!(
        (named.email.as_str(), named.is_from_desktop),
        (DESKTOP, true)
    );
    assert!(named.is_unanswered);
}

#[test]
fn the_script_says_a_blanked_or_ended_login_has_ended_and_nothing_else_of_it() {
    let folder = tempfile::tempdir().unwrap();
    let account = claude_json(&json!({"emailAddress": "seat@example.com"}));
    // As Claude Code 2.1.332 leaves it after Anthropic refused to renew it.
    let blanked = credentials(json!({
        "accessToken": "",
        "refreshToken": "",
        "expiresAt": 0,
        "scopes": ["user:inference"],
        "subscriptionType": "team",
    }));
    let marked = credentials(json!({
        "accessToken": ACCESS,
        "refreshToken": REFRESH,
        "expiresAt": 0,
        "loginEnded": "time_limit",
    }));
    let no_access = credentials(json!({"refreshToken": "", "expiresAt": 0}));
    for stored in [&blanked, &marked, &no_access] {
        let printed = run_program(folder.path(), &account, "", Some(stored));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&printed).unwrap(),
            json!({"emailAddress": "seat@example.com", "loginEnded": true}),
            "{stored}"
        );
        assert!(!printed.contains(ACCESS) && !printed.contains(REFRESH));
        let signed_in = parse(&printed).unwrap();
        assert!(signed_in.has_login_ended);
        assert_eq!(signed_in.email, "seat@example.com");
    }
}

#[test]
fn the_script_leaves_a_working_login_and_an_unknown_one_signed_in() {
    let folder = tempfile::tempdir().unwrap();
    let account = claude_json(&json!({"emailAddress": "seat@example.com"}));
    let still_valid = credentials(json!({"accessToken": ACCESS, "refreshToken": ""}));
    for stored in [
        Some(credentials(working_login())),
        // An access token without a refresh token still works until it expires.
        Some(still_valid),
        Some(credentials(
            json!({"accessToken": ACCESS, "refreshToken": null}),
        )),
        Some(json!({"claudeAiOauth": "not an object"})),
        Some(json!([1, 2])),
        Some(json!({})),
        // No credentials file at all: nothing says the sign-in ended.
        None,
    ] {
        let printed = run_program(folder.path(), &account, "", stored.as_ref());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&printed).unwrap(),
            json!({"emailAddress": "seat@example.com"}),
            "{stored:?}"
        );
        assert!(!parse(&printed).unwrap().has_login_ended);
    }
    std::fs::write(folder.path().join(".credentials.json"), b"{not json").unwrap();
    let printed = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg(program())
            .arg(folder.path().join(".claude.json"))
            .arg("")
            .arg(folder.path().join(".credentials.json")),
    )
    .unwrap();
    assert_eq!(
        parse(&String::from_utf8(printed.stdout).unwrap())
            .map(|signed_in| signed_in.has_login_ended),
        Some(false),
        "an unreadable file says nothing of the sign-in"
    );

    let nobody = run_program(
        folder.path(),
        &claude_json(&json!({})),
        "",
        Some(&credentials(json!({"refreshToken": ""}))),
    );
    assert_eq!(nobody.trim(), "{}", "no account, so no sign-in to end");
}

/// What the whole script prints, run by `sh` with `home` as `$HOME` and `config` as
/// `$CLAUDE_CONFIG_DIR`.
fn run_whole_script(home: &Path, config: Option<&str>) -> String {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(SCRIPT)
        .env("HOME", home)
        .env_remove("CLAUDE_CONFIG_DIR");
    if let Some(config) = config {
        command.env("CLAUDE_CONFIG_DIR", config);
    }
    let output = cm_platform::std_child_output(&mut command).unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_whole_script_finds_the_files_where_claude_code_keeps_them() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(
        run_whole_script(home.path(), None),
        "",
        "no file, no answer"
    );

    let account = claude_json(&json!({"emailAddress": "seat@example.com"}));
    std::fs::write(home.path().join(".claude.json"), &account).unwrap();
    std::fs::create_dir(home.path().join(".claude")).unwrap();
    let blanked = credentials(json!({"accessToken": "", "refreshToken": "", "expiresAt": 0}));
    std::fs::write(
        home.path().join(".claude/.credentials.json"),
        blanked.to_string(),
    )
    .unwrap();
    let ended = parse(&run_whole_script(home.path(), None)).unwrap();
    assert!(ended.has_login_ended);

    // A configuration folder of its own holds both files.
    let custom = home.path().join("config");
    std::fs::create_dir(&custom).unwrap();
    let other = claude_json(&json!({"emailAddress": "other@example.com"}));
    std::fs::write(custom.join(".claude.json"), &other).unwrap();
    std::fs::write(
        custom.join(".credentials.json"),
        credentials(working_login()).to_string(),
    )
    .unwrap();
    let signed_in = parse(&run_whole_script(home.path(), custom.to_str())).unwrap();
    assert_eq!(signed_in.email, "other@example.com");
    assert!(!signed_in.has_login_ended);

    // A relative one is left alone, as elsewhere in Claude Manager: the home folder is read.
    let relative = parse(&run_whole_script(home.path(), Some("config"))).unwrap();
    assert_eq!(relative.email, "seat@example.com");
    assert!(relative.has_login_ended);
}

const DESKTOP: &str = "desktop@example.com";

/// The answer about two sign-ins, as the script prints it.
fn both(cli: Option<&str>, login: Option<&str>, desktop: &str) -> serde_json::Value {
    let mut fields = json!({"desktopEmail": desktop, "organizationType": "claude_team"});
    if let Some(cli) = cli {
        fields["emailAddress"] = cli.into();
    }
    if let Some(login) = login {
        fields["cliLogin"] = login.into();
    }
    fields
}

#[test]
fn claude_desktops_account_counts_where_claude_code_has_no_sign_in() {
    let copied = answer(&both(Some(DESKTOP), None, "  Desktop@Example.com ")).unwrap();
    assert_eq!(copied.email, "Desktop@Example.com");
    assert!(copied.is_from_desktop);
    assert_eq!(
        copied.plan.name.as_deref(),
        Some("Team"),
        "the same account's"
    );
    // What Claude Code copied from an account Claude Desktop since left says nothing of this one.
    let left = answer(&both(Some("earlier@example.com"), None, DESKTOP)).unwrap();
    assert_eq!((left.email.as_str(), left.is_from_desktop), (DESKTOP, true));
    assert!(left.plan.is_empty());
    let never = answer(&both(None, None, DESKTOP)).unwrap();
    assert_eq!(
        (never.email.as_str(), never.is_from_desktop),
        (DESKTOP, true)
    );
    assert!(never.plan.is_empty());
    for counted in [&copied, &left, &never] {
        assert_eq!(counted.desktop, None, "it is the account itself");
    }

    for login in ["stored", "configured"] {
        let own = answer(&both(Some("cli@example.com"), Some(login), DESKTOP)).unwrap();
        assert_eq!(
            (own.email.as_str(), own.is_from_desktop),
            ("cli@example.com", false),
            "{login}"
        );
        assert_eq!(own.plan.name.as_deref(), Some("Team"));
        assert_eq!(own.desktop.as_deref(), Some(DESKTOP), "named beside it");
    }
    assert_eq!(answer(&both(None, Some("configured"), DESKTOP)), None);
}

#[test]
fn an_address_claude_desktop_could_not_have_is_no_address() {
    for odd in [
        "",
        "not-an-address",
        "two@example.com\nlines@example.com",
        "a@b",
    ] {
        assert_eq!(answer(&both(None, None, odd)), None, "{odd:?}");
        let own = answer(&both(Some("cli@example.com"), None, odd)).unwrap();
        assert!(!own.is_from_desktop, "{odd:?}");
    }
    let mut unknown = both(Some("cli@example.com"), None, DESKTOP);
    unknown["cliLogin"] = json!({"odd": 1});
    assert!(answer(&unknown).unwrap().is_from_desktop);
}

#[test]
fn only_claude_codes_own_sign_in_can_have_ended() {
    let mut ended = both(Some("cli@example.com"), Some("stored"), DESKTOP);
    ended["loginEnded"] = json!(true);
    let kept = answer(&ended).unwrap();
    assert!(kept.has_login_ended && !kept.is_from_desktop);
    let mut copied = both(Some("cli@example.com"), None, DESKTOP);
    copied["loginEnded"] = json!(true);
    assert!(!answer(&copied).unwrap().has_login_ended);
}

/// A home folder with Claude Desktop's record of `email`.
fn home_with_record(email: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join(".local/state/claude-manager");
    std::fs::create_dir_all(&folder).unwrap();
    let record = json!({"v": 1, "email": email, "at": 1_800_000_000_000_i64});
    std::fs::write(folder.join("desktop-account.json"), format!("{record}\n")).unwrap();
    home
}

/// A stand-in for the installed CLI: `auth status` prints `status`, anything else the version.
fn install_claude(home: &Path, status: &str) {
    use std::os::unix::fs::PermissionsExt;
    let bin = home.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let program = bin.join("claude");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\ncase \"$*\" in\n'auth status --json') printf '%s' '{status}' ;;\n\
             *) echo '2.1.334 (Claude Code)' ;;\nesac\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn the_whole_script_tells_both_sign_ins_where_claude_desktop_recorded_one() {
    let home = home_with_record(DESKTOP);
    let script = |home: &Path| run_whole_script(home, None);
    let parsed = |home: &Path| parse(&script(home));

    // Claude Desktop alone, before Claude Code ever wrote its file.
    install_claude(home.path(), r#"{"loggedIn": false, "authMethod": "none"}"#);
    let alone = parsed(home.path()).unwrap();
    assert_eq!(
        (alone.email.as_str(), alone.is_from_desktop),
        (DESKTOP, true)
    );
    // No `timeout` on a Mac, so no version there.
    assert!(matches!(
        alone.claude_version.as_deref(),
        None | Some("2.1.334")
    ));

    // What Claude Code copied from an account before.
    let file = home.path().join(".claude.json");
    std::fs::write(
        &file,
        claude_json(&json!({"emailAddress": "earlier@example.com"})),
    )
    .unwrap();
    let copied = parsed(home.path()).unwrap();
    assert_eq!(
        (copied.email.as_str(), copied.is_from_desktop),
        (DESKTOP, true)
    );

    // A long-lived token or an API key: whoever Claude Code names, as before.
    install_claude(
        home.path(),
        r#"{"loggedIn": true, "authMethod": "oauth_token"}"#,
    );
    let token = parsed(home.path()).unwrap();
    assert_eq!(
        (token.email.as_str(), token.is_from_desktop),
        ("earlier@example.com", false)
    );
    // So is a `claude` that cannot say.
    install_claude(home.path(), "nonsense");
    assert!(!parsed(home.path()).unwrap().is_from_desktop);

    // A sign-in of Claude Code's own, one that ended too; nothing of it leaves.
    install_claude(home.path(), r#"{"loggedIn": false}"#);
    std::fs::create_dir(home.path().join(".claude")).unwrap();
    let stored = home.path().join(".claude/.credentials.json");
    std::fs::write(&stored, credentials(working_login()).to_string()).unwrap();
    let printed = script(home.path());
    assert!(!printed.contains(ACCESS) && !printed.contains(REFRESH));
    assert!(!parse(&printed).unwrap().is_from_desktop);
    std::fs::write(
        &stored,
        credentials(json!({"accessToken": "", "refreshToken": ""})).to_string(),
    )
    .unwrap();
    let ended = parsed(home.path()).unwrap();
    assert!(ended.has_login_ended && !ended.is_from_desktop);
    // A credentials file with no sign-in of Claude Code's: other servers' tokens, say.
    std::fs::write(&stored, json!({"mcpOAuth": {}}).to_string()).unwrap();
    assert!(parsed(home.path()).unwrap().is_from_desktop);
    // One that cannot be read says nothing: as before.
    std::fs::write(&stored, "{not json").unwrap();
    assert!(!parsed(home.path()).unwrap().is_from_desktop);
    std::fs::remove_file(&stored).unwrap();

    // `.claude.json` unreadable for a moment names nobody, not Claude Desktop's account.
    std::fs::write(&file, "{\"oauthAccount").unwrap();
    assert_eq!(parsed(home.path()), None);
}

#[test]
fn the_whole_script_says_where_claude_code_did_not_answer() {
    let home = home_with_record(DESKTOP);
    install_claude(home.path(), "");
    let parsed = || parse(&run_whole_script(home.path(), None)).unwrap();
    let unsaid = parsed();
    assert_eq!(
        (unsaid.email.as_str(), unsaid.is_unanswered),
        (DESKTOP, true)
    );

    std::fs::write(
        home.path().join(".claude.json"),
        claude_json(&json!({"emailAddress": "seat@example.com"})),
    )
    .unwrap();
    std::fs::create_dir(home.path().join(".claude")).unwrap();
    std::fs::write(
        home.path().join(".claude/.credentials.json"),
        credentials(json!({"accessToken": "", "refreshToken": ""})).to_string(),
    )
    .unwrap();
    // Nothing else is set, so nobody has to ask.
    let ended = parsed();
    assert!(ended.has_login_ended && !ended.is_unanswered);

    let settings = home.path().join(".claude/settings.json");
    let token = json!({"env": {"ANTHROPIC_AUTH_TOKEN": "made-up"}});
    std::fs::write(&settings, token.to_string()).unwrap();
    let silent = parsed();
    assert_eq!(silent.email, "seat@example.com");
    assert!(silent.is_unanswered && !silent.has_login_ended);

    install_claude(
        home.path(),
        r#"{"loggedIn": true, "authMethod": "oauth_token"}"#,
    );
    let token = parsed();
    assert!(!token.is_unanswered && !token.has_login_ended);
}

#[test]
fn without_a_usable_record_the_script_prints_what_it_always_did() {
    let account = claude_json(&json!({"emailAddress": "seat@example.com"}));
    let plain = tempfile::tempdir().unwrap();
    std::fs::write(plain.path().join(".claude.json"), &account).unwrap();
    let expected = run_whole_script(plain.path(), None);
    assert_eq!(expected, "{\"emailAddress\": \"seat@example.com\"}\n");

    let home = home_with_record(DESKTOP);
    // Were it asked, this would be answered as signed out.
    install_claude(home.path(), r#"{"loggedIn": false}"#);
    std::fs::remove_file(home.path().join(".local/bin/claude")).unwrap();
    std::fs::write(home.path().join(".claude.json"), &account).unwrap();
    let record = home
        .path()
        .join(".local/state/claude-manager/desktop-account.json");
    let long = format!("{}@example.com", "a".repeat(MAX_EMAIL_LEN));
    for odd in [
        String::new(),
        "not json".to_owned(),
        "[]".to_owned(),
        json!({"v": 1, "at": 1}).to_string(),
        json!({"v": 1, "email": 7}).to_string(),
        json!({"v": 1, "email": ""}).to_string(),
        json!({"v": 1, "email": long}).to_string(),
        json!({"v": 1, "email": DESKTOP, "more": "x".repeat(5000)}).to_string(),
    ] {
        std::fs::write(&record, &odd).unwrap();
        assert_eq!(run_whole_script(home.path(), None), expected, "{odd:.60}");
    }
    // Links are not followed.
    let elsewhere = home.path().join("elsewhere.json");
    std::fs::write(&elsewhere, json!({"v": 1, "email": DESKTOP}).to_string()).unwrap();
    std::fs::remove_file(&record).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &record).unwrap();
    assert_eq!(run_whole_script(home.path(), None), expected);
}
