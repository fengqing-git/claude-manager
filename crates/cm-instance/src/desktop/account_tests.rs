use std::path::Path;
use std::process::{Command, Output, Stdio};

use super::*;

const SEAT: &str = "seat@example.com";
const TOKEN: &str = "stand-in-token";

/// Runs `body` with `source` as the module `module` and `folder` as `folder`.
fn python(source: &str, folder: &Path, body: &str) -> String {
    let script = folder.join("module_under_test.py");
    std::fs::write(&script, source).unwrap();
    let harness = format!(
        "import importlib.util, json, os, stat, sys\n\
         spec = importlib.util.spec_from_file_location('module_under_test', sys.argv[1])\n\
         module = importlib.util.module_from_spec(spec)\n\
         spec.loader.exec_module(module)\n\
         folder = sys.argv[2]\n{body}\n"
    );
    let output = run(Command::new("python3")
        .args(["-I", "-c", &harness])
        .arg(&script)
        .arg(folder));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn run(command: &mut Command) -> Output {
    cm_platform::std_child_output(command.stdin(Stdio::null())).unwrap()
}

/// Records as the hook does in a session with `environment`, in a home folder of its own.
fn hook(home: &Path, environment: &str) {
    let folder = tempfile::tempdir().unwrap();
    python(
        DESKTOP_ACCOUNT_HOOK,
        folder.path(),
        &format!(
            "import pwd, types\n\
             os.environ.clear()\n\
             os.environ.update({environment})\n\
             pwd.getpwuid = lambda uid: types.SimpleNamespace(pw_dir={home:?})\n\
             module.main()"
        ),
    );
}

fn desktop_with(email: &str) -> String {
    serde_json::json!({
        "CLAUDE_CODE_ENTRYPOINT": "claude-desktop",
        "CLAUDE_CODE_USER_EMAIL": email,
        "CLAUDE_CODE_OAUTH_TOKEN": TOKEN,
    })
    .to_string()
}

fn folder(home: &Path) -> std::path::PathBuf {
    home.join(".local/state/claude-manager")
}

fn read(home: &Path, name: &str) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(folder(home).join(name)).ok()?;
    assert!(!text.contains(TOKEN));
    Some(serde_json::from_str(&text).unwrap())
}

fn recorded(home: &Path) -> Option<serde_json::Value> {
    read(home, "desktop-account.json")
}

#[test]
fn the_hook_keeps_the_address_and_the_time_for_the_user_alone() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    hook(home.path(), &desktop_with(SEAT));
    let record = recorded(home.path()).unwrap();
    assert_eq!(record["v"], 1);
    assert_eq!(record["email"], SEAT);
    assert!(record["at"].as_i64().unwrap() > 1_700_000_000_000);
    assert_eq!(record.as_object().unwrap().len(), 3, "nothing else");
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode(&folder(home.path()).join("desktop-account.json")),
        0o600
    );
    assert_eq!(mode(&folder(home.path())), 0o700);

    hook(home.path(), &desktop_with("next@example.com"));
    assert_eq!(recorded(home.path()).unwrap()["email"], "next@example.com");
    let names: Vec<_> = std::fs::read_dir(folder(home.path())).unwrap().collect();
    assert_eq!(names.len(), 1, "nothing half written stays");
}

#[test]
fn the_hook_records_nothing_outside_claude_desktop_or_without_an_address() {
    let home = tempfile::tempdir().unwrap();
    for environment in [
        "{}".to_owned(),
        r#"{"CLAUDE_CODE_USER_EMAIL": "seat@example.com"}"#.to_owned(),
        r#"{"CLAUDE_CODE_ENTRYPOINT": "cli", "CLAUDE_CODE_USER_EMAIL": "seat@example.com"}"#.to_owned(),
        r#"{"CLAUDE_CODE_ENTRYPOINT": "claude-desktop-3p", "CLAUDE_CODE_USER_EMAIL": "seat@example.com"}"#.to_owned(),
        r#"{"CLAUDE_CODE_ENTRYPOINT": "claude-desktop"}"#.to_owned(),
        desktop_with(""),
        desktop_with("nobody"),
        desktop_with("two words@example.com"),
        desktop_with("line\nbreak@example.com"),
        desktop_with(&format!("{}@example.com", "a".repeat(250))),
    ] {
        hook(home.path(), &environment);
        assert_eq!(recorded(home.path()), None, "{environment:.80}");
        let is_api = environment.contains("claude-desktop-3p");
        let api = read(home.path(), "desktop-api.json");
        assert_eq!(api.is_some(), is_api, "{environment:.80}");
        let _ = std::fs::remove_file(folder(home.path()).join("desktop-api.json"));
    }
}

#[test]
fn a_claude_desktop_that_works_with_an_api_leaves_only_that_it_does() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    hook(home.path(), &desktop_with(SEAT));
    let api = serde_json::json!({
        "CLAUDE_CODE_ENTRYPOINT": "claude-desktop-3p",
        "CLAUDE_CODE_USER_EMAIL": "other@example.com",
        "ANTHROPIC_API_KEY": TOKEN,
        "ANTHROPIC_BASE_URL": "https://gateway.example.com",
    });
    hook(home.path(), &api.to_string());
    let name = "desktop-api.json";
    let record = read(home.path(), name).unwrap();
    assert_eq!(record["v"], 1);
    assert!(record["at"].as_i64().unwrap() > 1_700_000_000_000);
    assert_eq!(record.as_object().unwrap().len(), 2, "nothing else");
    let path = folder(home.path()).join(name);
    let mode = std::fs::metadata(path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(recorded(home.path()).unwrap()["email"], SEAT, "stays");
    let names = std::fs::read_dir(folder(home.path())).unwrap();
    assert_eq!(names.count(), 2, "nothing half written stays");
}

#[test]
fn the_hook_follows_no_links() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".local")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), home.path().join(".local/state")).unwrap();
    hook(home.path(), &desktop_with(SEAT));
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);

    // A link in place of the record is replaced, not followed.
    std::fs::remove_file(home.path().join(".local/state")).unwrap();
    std::fs::create_dir_all(folder(home.path())).unwrap();
    let target = elsewhere.path().join("target");
    std::fs::write(&target, "kept").unwrap();
    let record = folder(home.path()).join("desktop-account.json");
    std::os::unix::fs::symlink(&target, &record).unwrap();
    hook(home.path(), &desktop_with(SEAT));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept");
    assert!(!record.is_symlink());
    assert_eq!(recorded(home.path()).unwrap()["email"], SEAT);
}

#[test]
fn the_hook_prints_nothing_and_succeeds_whatever_happens() {
    let folder = tempfile::tempdir().unwrap();
    let script = folder.path().join("account.py");
    std::fs::write(&script, DESKTOP_ACCOUNT_HOOK).unwrap();
    // Not a session of Claude Desktop's; run as Claude Code runs it.
    let quiet = run(Command::new("/usr/bin/python3")
        .arg("-IS")
        .arg(&script)
        .env("CLAUDE_CODE_ENTRYPOINT", "cli"));
    assert!(quiet.status.success());
    assert!(quiet.stdout.is_empty() && quiet.stderr.is_empty());
    // A home folder that is not one.
    hook(&folder.path().join("account.py"), &desktop_with(SEAT));
    hook(&folder.path().join("missing"), &desktop_with(SEAT));
}

#[test]
fn the_monitoring_hook_takes_the_same_addresses() {
    let folder = tempfile::tempdir().unwrap();
    let body = "found = [module.session_desktop(e) for e in json.load(open(os.path.join(folder, 'cases.json')))]\n\
                print(json.dumps(found))";
    let cases = serde_json::json!([
        {"CLAUDE_CODE_ENTRYPOINT": "claude-desktop", "CLAUDE_CODE_USER_EMAIL": SEAT},
        {"CLAUDE_CODE_ENTRYPOINT": "cli", "CLAUDE_CODE_USER_EMAIL": SEAT},
        {"CLAUDE_CODE_ENTRYPOINT": "claude-desktop"},
        {"CLAUDE_CODE_USER_EMAIL": SEAT},
    ]);
    std::fs::write(folder.path().join("cases.json"), cases.to_string()).unwrap();
    for source in [DESKTOP_ACCOUNT_HOOK, crate::monitor_hooks::MONITOR_HOOK] {
        let printed = python(source, folder.path(), body);
        let found: serde_json::Value = serde_json::from_str(&printed).unwrap();
        assert_eq!(found, serde_json::json!([SEAT, null, null, null]));
    }
}

#[test]
fn a_session_in_the_second_place_is_its_accounts_and_never_the_accounts_own() {
    let folder = tempfile::tempdir().unwrap();
    let body = "from pathlib import Path\n\
         second = os.path.join(folder, '.claude-desktop')\n\
         own = {'CLAUDE_CONFIG_DIR': os.path.join(folder, '.claude')}\n\
         env = {'CLAUDE_CONFIG_DIR': second}\n\
         told = lambda e: module.session_account(e, folder)\n\
         found = [told({}), told(own), told(env)]\n\
         os.mkdir(second)\n\
         config = Path(second, '.claude.json')\n\
         for text in ('{', '{}', json.dumps({'oauthAccount': {'emailAddress': 'two words@x.y'}}),\n\
         \x20            json.dumps({'oauthAccount': {'emailAddress': 'desk@example.com'}})):\n\
         \x20   config.write_text(text); found.append(told(env))\n\
         desktop = {**env, 'CLAUDE_CODE_ENTRYPOINT': 'claude-desktop',\n\
         \x20          'CLAUDE_CODE_USER_EMAIL': 'code@example.com'}\n\
         found.append(told(desktop))\n\
         os.rename(config, config.with_name('real')); os.symlink('real', config)\n\
         found.append(told(env))\n\
         print(json.dumps(found))";
    let printed = python(crate::monitor_hooks::MONITOR_HOOK, folder.path(), body);
    let found: serde_json::Value = serde_json::from_str(&printed).unwrap();
    let unknown = "unknown@claude-desktop.invalid";
    assert_eq!(
        found,
        serde_json::json!([
            null,
            null,
            unknown,
            unknown,
            unknown,
            unknown,
            "desk@example.com",
            "code@example.com",
            unknown
        ])
    );
    let spaced = crate::engine_place::SECOND_FOLDER;
    assert!(crate::monitor_hooks::MONITOR_HOOK.contains(&format!("\"{spaced}\"")));
}

#[test]
fn the_watcher_says_when_either_account_may_have_changed() {
    let folder = tempfile::tempdir().unwrap();
    let printed = python(
        WATCH,
        folder.path(),
        "record, api, claude = (os.path.join(folder, n) for n in ('one', 'api', '.claude.json'))\n\
         watch = module.Watch([record, api], claude)\n\
         found = [watch.look(), watch.look()]\n\
         def write(path, text):\n\
         \x20   open(path + '.tmp', 'w').write(text); os.rename(path + '.tmp', path)\n\
         named = lambda email, n: json.dumps({'n': n, 'oauthAccount': {'emailAddress': email}})\n\
         write(record, 'a'); found.append(watch.look())\n\
         write(record, 'b'); found.append(watch.look())\n\
         write(api, 'a'); found.append(watch.look())\n\
         write(claude, named('a@example.com', 1)); found.append(watch.look())\n\
         write(claude, named('a@example.com', 2)); found.append(watch.look())\n\
         write(claude, '{\"oauthAcc'); found.append(watch.look())\n\
         write(claude, named('b@example.com', 3)); found.append(watch.look())\n\
         os.unlink(claude); found.append(watch.look())\n\
         os.unlink(record); found.append(watch.look())\n\
         found.append(watch.look())\n\
         print(json.dumps(found))",
    );
    let found: Vec<bool> = serde_json::from_str(&printed).unwrap();
    assert_eq!(
        found,
        [
            true, false, // the first look, and nothing since
            true, true, true, // either record
            true, false, false, true, // who `.claude.json` names, not what else it holds
            true, true, false
        ]
    );
}

#[test]
fn the_command_names_itself_and_quotes_the_watcher() {
    let command = command();
    assert!(command.starts_with("# cm-desktop-account: watch\nexec python3 -I -c "));
    let checked = run(Command::new("sh").args(["-n", "-c", &command]));
    assert!(checked.status.success());
}
