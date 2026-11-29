//! The helper runs for real with the host's Python against a scratch home folder.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::*;

const BRIDGE: &str = crate::MCP_BRIDGE;

struct Home {
    directory: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("home")).unwrap();
        std::fs::write(directory.path().join("features.py"), SCRIPT).unwrap();
        Self { directory }
    }

    fn home(&self) -> PathBuf {
        self.directory.path().join("home")
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.home().join(relative)
    }

    fn config(&self) -> PathBuf {
        self.path(".config/Claude/claude_desktop_config.json")
    }

    /// Runs the helper as Linux would, with Claude Desktop running or not.
    fn run(&self, preparation: &DesktopPreparation, is_app_running: bool) -> DesktopPrepared {
        let output = self.run_raw(&request(preparation).to_string(), is_app_running);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        parse(&output.stdout, preparation).unwrap()
    }

    fn run_raw(&self, input: &str, is_app_running: bool) -> std::process::Output {
        use std::io::Write;
        let harness = "import importlib.util, sys\n\
             spec = importlib.util.spec_from_file_location('features', sys.argv[1])\n\
             module = importlib.util.module_from_spec(spec)\n\
             spec.loader.exec_module(module)\n\
             running = sys.argv[3] == 'running'\n\
             module.app_running = lambda: running\n\
             module.main(sys.argv[2])\n";
        let mut command = Command::new("python3");
        command
            .arg("-I")
            .arg("-c")
            .arg(harness)
            .arg(self.directory.path().join("features.py"))
            .arg(self.home())
            .arg(if is_app_running { "running" } else { "stopped" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

fn plugin(team: &str) -> DesktopPlugin {
    DesktopPlugin::default()
        .with_file(".claude-plugin/plugin.json", r#"{"name":"cm-desktop"}"#)
        .with_file("hooks/hooks.json", r#"{"hooks":{}}"#)
        .with_file(".mcp.json", team)
}

fn ours(id: &str) -> Value {
    json!({"command": BRIDGE, "args": ["connect", id]})
}

fn chat(servers: &[(&str, &str)]) -> DesktopPreparation {
    DesktopPreparation {
        plugin: None,
        chat_servers: Some(
            servers
                .iter()
                .map(|(name, id)| ((*name).to_owned(), ours(id)))
                .collect(),
        ),
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn a_plugin_is_named_by_its_content() {
    let first = plugin("{}");
    assert_eq!(first.folder_name(), plugin("{}").folder_name());
    assert_ne!(first.folder_name(), plugin("{ }").folder_name());
    let name = first.folder_name();
    assert_eq!(name.len(), "plugin-".len() + DIGEST_CHARS);
    assert!(
        name["plugin-".len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    );
}

#[test]
fn writes_the_plugin_privately_once_and_removes_older_ones() {
    let home = Home::new();
    let first = plugin(r#"{"mcpServers":{"team":{}}}"#);
    let prepared = home.run(
        &DesktopPreparation {
            plugin: Some(first.clone()),
            chat_servers: None,
        },
        false,
    );
    let folder = home.path(&format!(".cache/cm-desktop/{}", first.folder_name()));
    assert_eq!(
        prepared.plugin_dir.as_deref(),
        Some(folder.to_str().unwrap())
    );
    assert_eq!(prepared.chat, ChatConfigState::Skipped);
    assert_eq!(mode(&home.path(".cache/cm-desktop")), 0o700);
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&folder.join(".claude-plugin")), 0o700);
    for (path, contents) in first.files() {
        assert_eq!(
            std::fs::read_to_string(folder.join(path)).unwrap(),
            *contents
        );
        assert_eq!(mode(&folder.join(path)), 0o600, "{path}");
    }
    assert!(!home.config().exists(), "the Chat tab was not asked about");

    // The same plugin again: the folder stays as it is.
    let inode = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&folder).unwrap());
    let again = home.run(
        &DesktopPreparation {
            plugin: Some(first.clone()),
            chat_servers: None,
        },
        false,
    );
    assert_eq!(again.plugin_dir, prepared.plugin_dir);
    assert_eq!(again.removed, 0);
    assert_eq!(
        std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&folder).unwrap()),
        inode
    );

    // A folder someone changed is written again; the changed one goes.
    std::fs::write(folder.join("hooks/hooks.json"), "{}").unwrap();
    let rewritten = home.run(
        &DesktopPreparation {
            plugin: Some(first.clone()),
            chat_servers: None,
        },
        false,
    );
    assert_eq!(rewritten.removed, 1);
    assert_eq!(
        std::fs::read_to_string(folder.join("hooks/hooks.json")).unwrap(),
        r#"{"hooks":{}}"#
    );

    // Another plugin takes its place; the old one and any leftover go.
    std::fs::create_dir(home.path(".cache/cm-desktop/.scratch-0000")).unwrap();
    std::fs::write(home.path(".cache/cm-desktop/keep-me"), "not ours").unwrap();
    let second = plugin("{}");
    let replaced = home.run(
        &DesktopPreparation {
            plugin: Some(second.clone()),
            chat_servers: None,
        },
        false,
    );
    assert!(
        replaced
            .plugin_dir
            .unwrap()
            .ends_with(&second.folder_name())
    );
    assert_eq!(replaced.removed, 2, "the old plugin and the leftover");
    let mut left: Vec<String> = std::fs::read_dir(home.path(".cache/cm-desktop"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["keep-me".to_owned(), second.folder_name()]);

    // No plugin: none is left.
    let none = home.run(&DesktopPreparation::default(), false);
    assert_eq!(none.plugin_dir, None);
    assert_eq!(none.removed, 1);
    assert!(
        !home
            .path(".cache/cm-desktop")
            .join(second.folder_name())
            .exists()
    );
}

#[test]
fn refuses_a_cache_folder_that_is_a_link() {
    let home = Home::new();
    let elsewhere = home.directory.path().join("elsewhere");
    std::fs::create_dir_all(home.path(".cache")).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, home.path(".cache/cm-desktop")).unwrap();
    let prepared = home.run(
        &DesktopPreparation {
            plugin: Some(plugin("{}")),
            chat_servers: None,
        },
        false,
    );
    assert_eq!(prepared.plugin_dir, None);
    assert_eq!(prepared.plugin_problem, Some(PluginProblem::Folder));
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn merges_our_chat_servers_and_keeps_everything_else() {
    let home = Home::new();
    std::fs::create_dir_all(home.config().parent().unwrap()).unwrap();
    let user = json!({
        "globalShortcut": "Ctrl+Space",
        "mcpServers": {
            "filesystem": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "/home/u"]},
            "cm-old": ours("user:old"),
            "cm-mine": {"command": "/usr/bin/my-server"},
        },
        "preferences": {"menuBarEnabled": false},
    });
    // Written in the user's own order, which the merge keeps.
    let text = format!(
        r#"{{"globalShortcut": "Ctrl+Space", "mcpServers": {{"filesystem": {}, "cm-old": {}, "cm-mine": {}}}, "preferences": {}}}"#,
        user["mcpServers"]["filesystem"],
        user["mcpServers"]["cm-old"],
        user["mcpServers"]["cm-mine"],
        user["preferences"],
    );
    std::fs::write(home.config(), text).unwrap();
    std::fs::set_permissions(home.config(), std::fs::Permissions::from_mode(0o644)).unwrap();

    let wanted = chat(&[
        ("cm-host", "builtin:hostctl"),
        ("cm-mine", "manual:mine"),
        ("cm-cm-pages", "builtin:pages"),
    ]);
    let prepared = home.run(&wanted, false);
    assert_eq!(prepared.chat, ChatConfigState::Written);
    assert_eq!(prepared.conflicts, 1, "the user's own cm-mine stays theirs");
    assert_eq!(prepared.plugin_dir, None);
    let merged = read_json(&home.config());
    assert_eq!(merged["globalShortcut"], "Ctrl+Space");
    assert_eq!(merged["preferences"], user["preferences"]);
    let servers = merged["mcpServers"].as_object().unwrap();
    let names: Vec<&str> = servers.keys().map(String::as_str).collect();
    assert_eq!(names, ["cm-cm-pages", "cm-host", "cm-mine", "filesystem"]);
    let text = std::fs::read_to_string(home.config()).unwrap();
    let position = |name: &str| text.find(&format!("\"{name}\":")).unwrap();
    assert!(
        position("globalShortcut") < position("mcpServers")
            && position("mcpServers") < position("filesystem")
            && position("filesystem") < position("cm-mine")
            && position("cm-mine") < position("cm-cm-pages")
            && position("cm-cm-pages") < position("cm-host")
            && position("cm-host") < position("preferences"),
        "the user's order stays and ours come last, by name: {text}"
    );
    assert_eq!(servers["filesystem"], user["mcpServers"]["filesystem"]);
    assert_eq!(servers["cm-mine"], json!({"command": "/usr/bin/my-server"}));
    assert_eq!(servers["cm-host"], ours("builtin:hostctl"));
    assert_eq!(mode(&home.config()), 0o644, "its permissions stay");

    // Again: nothing to write.
    let before = std::fs::read(home.config()).unwrap();
    let modified = std::fs::metadata(home.config())
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(home.run(&wanted, false).chat, ChatConfigState::Current);
    assert_eq!(std::fs::read(home.config()).unwrap(), before);
    assert_eq!(
        std::fs::metadata(home.config())
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );

    // Ours go when there are none; the user's stay.
    assert_eq!(home.run(&chat(&[]), false).chat, ChatConfigState::Written);
    let emptied = read_json(&home.config());
    let names: Vec<&String> = emptied["mcpServers"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["cm-mine", "filesystem"]);
    let leftovers: Vec<_> = std::fs::read_dir(home.config().parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "no scratch file is left: {leftovers:?}");
}

#[test]
fn creates_the_file_only_for_servers_and_leaves_odd_files_alone() {
    let home = Home::new();
    assert_eq!(home.run(&chat(&[]), false).chat, ChatConfigState::Current);
    assert!(
        !home.path(".config").exists(),
        "nothing to add, nothing made"
    );

    assert_eq!(
        home.run(&chat(&[("cm-host", "builtin:hostctl")]), true)
            .chat,
        ChatConfigState::Running
    );
    assert!(!home.config().exists(), "never while Claude Desktop runs");

    assert_eq!(
        home.run(&chat(&[("cm-host", "builtin:hostctl")]), false)
            .chat,
        ChatConfigState::Written
    );
    assert_eq!(
        read_json(&home.config()),
        json!({"mcpServers": {"cm-host": ours("builtin:hostctl")}})
    );
    assert_eq!(mode(&home.config()), 0o600);
    assert_eq!(mode(&home.path(".config/Claude")), 0o700);

    for odd in ["{not json", "[1, 2]", r#"{"mcpServers": []}"#, "\u{feff}{}"] {
        std::fs::write(home.config(), odd).unwrap();
        assert_eq!(
            home.run(&chat(&[("cm-host", "builtin:hostctl")]), false)
                .chat,
            ChatConfigState::Malformed,
            "{odd}"
        );
        assert_eq!(std::fs::read_to_string(home.config()).unwrap(), odd);
    }

    std::fs::remove_file(home.config()).unwrap();
    let target = home.directory.path().join("target.json");
    std::fs::write(&target, "{}").unwrap();
    std::os::unix::fs::symlink(&target, home.config()).unwrap();
    assert_eq!(
        home.run(&chat(&[("cm-host", "builtin:hostctl")]), false)
            .chat,
        ChatConfigState::Unsupported
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "{}");
}

#[test]
fn only_our_own_entries_reach_the_helper() {
    let mut servers = Map::new();
    servers.insert("cm-host".into(), ours("builtin:hostctl"));
    servers.insert("host".into(), ours("builtin:hostctl"));
    servers.insert(
        "cm-other".into(),
        json!({"command": "/bin/sh", "args": ["connect"]}),
    );
    let request = request(&DesktopPreparation {
        plugin: None,
        chat_servers: Some(servers),
    });
    assert_eq!(request["plugin"], Value::Null);
    assert_eq!(request["chat"]["prefix"], DESKTOP_CHAT_PREFIX);
    assert_eq!(request["chat"]["bridge"], BRIDGE);
    let names: Vec<&String> = request["chat"]["servers"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(names, ["cm-host"]);
}

#[test]
fn the_helper_refuses_requests_that_are_not_ours() {
    let home = Home::new();
    for bad in [
        json!({"plugin": {"name": "../x", "files": {"a": "b"}}}),
        json!({"plugin": {"name": "plugin-0123456789abcdef", "files": {"../a": "b"}}}),
        json!({"plugin": {"name": "plugin-0123456789abcdef", "files": {}}}),
        json!({"chat": {"prefix": "cm-", "bridge": BRIDGE, "servers": {"other": ours("x")}}}),
    ] {
        let output = home.run_raw(&bad.to_string(), false);
        assert!(!output.status.success(), "{bad}");
        assert!(output.stdout.is_empty(), "{bad}");
    }
    assert!(!home.path(".cache").exists());
}

#[test]
fn answers_are_checked_before_use() {
    let preparation = DesktopPreparation {
        plugin: Some(plugin("{}")),
        chat_servers: None,
    };
    let name = plugin("{}").folder_name();
    let good =
        format!(r#"{{"plugin":"/home/u/.cache/cm-desktop/{name}","removed":0,"chat":"skipped"}}"#);
    assert_eq!(
        parse(good.as_bytes(), &preparation)
            .unwrap()
            .plugin_dir
            .as_deref(),
        Some(format!("/home/u/.cache/cm-desktop/{name}").as_str())
    );
    for bad in [
        r#"{"plugin":"/home/u/.cache/cm-desktop/plugin-ffffffffffffffff","chat":"skipped"}"#
            .to_owned(),
        format!(r#"{{"plugin":"relative/.cache/cm-desktop/{name}","chat":"skipped"}}"#),
        format!(r#"{{"plugin":"/a:b/.cache/cm-desktop/{name}","chat":"skipped"}}"#),
        format!(r#"{{"plugin":"/home/../.cache/cm-desktop/{name}","chat":"skipped"}}"#),
        r#"{"plugin":null,"chat":"maybe"}"#.to_owned(),
        r#"{"plugin":null,"chat":"skipped","extra":1}"#.to_owned(),
        "not json".to_owned(),
    ] {
        assert!(parse(bad.as_bytes(), &preparation).is_err(), "{bad}");
    }
    let without = DesktopPreparation::default();
    assert!(
        parse(good.as_bytes(), &without).is_err(),
        "no plugin was asked for"
    );
}
