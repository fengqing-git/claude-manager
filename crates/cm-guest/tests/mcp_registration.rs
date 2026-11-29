//! Runs the guest registrar as a real Python subprocess in isolated home folders.
#![cfg(unix)]

use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use cm_platform::spawn_std_child;
use serde_json::{Value, json};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

struct Fixture {
    _directory: tempfile::TempDir,
    home: PathBuf,
}

impl Fixture {
    fn new() -> TestResult<Self> {
        let directory = tempfile::tempdir()?;
        let home = directory.path().canonicalize()?;
        Ok(Self {
            _directory: directory,
            home,
        })
    }

    fn config(&self) -> PathBuf {
        self.home.join(".claude.json")
    }

    fn cache(&self) -> PathBuf {
        self.home.join(".cache/cm-mcp")
    }

    fn read(&self) -> TestResult<Value> {
        Ok(serde_json::from_slice(&std::fs::read(self.config())?)?)
    }

    fn write(&self, value: Value) -> TestResult {
        std::fs::write(self.config(), serde_json::to_vec(&value)?)?;
        Ok(())
    }

    fn command(&self) -> Command {
        let mut command = Command::new("python3");
        command
            .arg("-I")
            .env("HOME", &self.home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .current_dir(&self.home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, payload: Value) -> TestResult<Value> {
        let mut command = self.command();
        command.arg(script());
        let output = run(command, &serde_json::to_vec(&payload)?)?;
        assert!(
            output.status.success(),
            "registrar failed: {:?}",
            output.status
        );
        assert!(output.stderr.is_empty());
        counts(&output.stdout)
    }

    fn reject(&self, body: &[u8]) -> TestResult {
        let mut command = self.command();
        command.arg(script());
        let output = run(command, body)?;
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(
            output.stderr,
            b"cm-mcp-sync: registration could not safely update the Claude configuration\n"
        );
        Ok(())
    }
}

/// The registrar's counts, once it named the state of the files it read.
fn counts(stdout: &[u8]) -> TestResult<Value> {
    let mut reply: Value = serde_json::from_slice(stdout)?;
    let files = reply
        .as_object_mut()
        .and_then(|reply| reply.remove("files"));
    assert!(
        files.as_ref().and_then(Value::as_str).is_some_and(
            |files| files.len() == 64 && files.bytes().all(|byte| byte.is_ascii_hexdigit())
        ),
        "no token of the files: {files:?}"
    );
    Ok(reply)
}

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/cm-mcp-sync")
}

fn has_python() -> bool {
    let output = cm_platform::std_child_output(Command::new("python3").args([
        "-I",
        "-c",
        "import sys; print(sys.version_info >= (3, 9))",
    ]));
    let usable = output.is_ok_and(|output| output.stdout.starts_with(b"True"));
    if !usable {
        eprintln!("skipped: no python3 3.9 or later");
    }
    usable
}

fn wait(child: &mut Child) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("the registrar did not end within its time limit".into())
}

fn run(mut command: Command, body: &[u8]) -> TestResult<Output> {
    let mut child = spawn_std_child(&mut command)?;
    let mut input = child.stdin.take().ok_or("registrar stdin")?;
    let _ = input.write_all(body);
    drop(input);
    wait(&mut child)?;
    Ok(child.wait_with_output()?)
}

fn snapshot(servers: Value) -> Value {
    json!({"version": 1, "mcpServers": servers, "projects": {}})
}

fn mode(path: impl AsRef<Path>) -> TestResult<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
}

#[test]
fn managed_servers_update_and_withdraw_without_touching_user_settings() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let fixture = Fixture::new()?;
    fixture.write(json!({
        "numStartups": 9,
        "theme": "dark",
        "mcpServers": {"guest": {"command": "guest-tool"}}
    }))?;
    let first = snapshot(json!({
        "host": {"type": "stdio", "command": "host-first", "args": ["a"]},
        "web": {"type": "http", "url": "https://mcp.example.test/mcp",
            "headers": {"X-Test": "private-test-value"}}
    }));
    assert_eq!(
        fixture.run(first.clone())?,
        json!({"registered": 2, "conflicts": 0})
    );
    let config_before = std::fs::metadata(fixture.config())?;
    let state_before = std::fs::metadata(fixture.cache().join("registration.json"))?;
    assert_eq!(
        fixture.run(first)?,
        json!({"registered": 2, "conflicts": 0})
    );
    let config_after = std::fs::metadata(fixture.config())?;
    let state_after = std::fs::metadata(fixture.cache().join("registration.json"))?;
    assert_eq!(
        (config_before.ino(), config_before.modified()?),
        (config_after.ino(), config_after.modified()?)
    );
    assert_eq!(
        (state_before.ino(), state_before.modified()?),
        (state_after.ino(), state_after.modified()?)
    );
    std::fs::write(
        fixture.config(),
        serde_json::to_vec_pretty(&fixture.read()?)?,
    )?;
    let pretty = std::fs::read(fixture.config())?;
    fixture.run(snapshot(json!({
        "host": {"type": "stdio", "command": "host-first", "args": ["a"]},
        "web": {"type": "http", "url": "https://mcp.example.test/mcp",
            "headers": {"X-Test": "private-test-value"}}
    })))?;
    assert_eq!(std::fs::read(fixture.config())?, pretty);
    assert_eq!(mode(fixture.config())?, 0o600);
    assert_eq!(mode(fixture.cache())?, 0o700);
    assert_eq!(mode(fixture.cache().join("registration.json"))?, 0o600);
    let record = std::fs::read_to_string(fixture.cache().join("registration.json"))?;
    assert!(!record.contains("private-test-value"));
    assert!(!record.contains("https://mcp.example.test"));
    assert!(!fixture.cache().join("registration-journal.json").exists());
    let changed = snapshot(json!({"host": {"type": "stdio", "command": "host-second"}}));
    assert_eq!(
        fixture.run(changed)?,
        json!({"registered": 1, "conflicts": 0})
    );
    let config = fixture.read()?;
    assert_eq!(config["mcpServers"]["host"]["command"], "host-second");
    assert!(config["mcpServers"].get("web").is_none());
    assert_eq!(config["numStartups"], 9);
    assert_eq!(config["theme"], "dark");
    assert_eq!(
        fixture.run(snapshot(json!({})))?,
        json!({"registered": 0, "conflicts": 0})
    );
    assert_eq!(
        fixture.read()?["mcpServers"],
        json!({"guest": {"command": "guest-tool"}})
    );
    Ok(())
}

#[test]
fn same_name_and_user_modified_entries_are_never_overwritten_or_removed() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let fixture = Fixture::new()?;
    fixture.write(json!({"mcpServers": {"collision": {"command": "guest-owned"}}}))?;
    assert_eq!(
        fixture.run(snapshot(json!({
            "collision": {"command": "host-owned"}, "managed": {"command": "initial"}
        })))?,
        json!({"registered": 1, "conflicts": 1})
    );
    let mut config = fixture.read()?;
    config["mcpServers"]["managed"] = json!({"command": "guest-modified"});
    config["guestField"] = json!(true);
    fixture.write(config)?;
    assert_eq!(
        fixture.run(snapshot(json!({"managed": {"command": "replacement"}})))?,
        json!({"registered": 0, "conflicts": 1})
    );
    fixture.run(snapshot(json!({})))?;
    let config = fixture.read()?;
    assert_eq!(config["mcpServers"]["managed"]["command"], "guest-modified");
    assert_eq!(config["mcpServers"]["collision"]["command"], "guest-owned");
    assert_eq!(config["guestField"], true);
    Ok(())
}

#[test]
fn project_registration_preserves_project_fields_and_never_writes_project_files() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let fixture = Fixture::new()?;
    let project = fixture.home.join("shared project");
    std::fs::create_dir(&project)?;
    let project_file = project.join(".mcp.json");
    std::fs::write(&project_file, "host-project-marker")?;
    fixture.write(
        json!({"projects": {project.to_str().ok_or("project path")?: {
            "allowedTools": ["Read"], "mcpServers": {"guest": {"command": "guest"}}
        }}}),
    )?;
    let payload = json!({"version": 1, "mcpServers": {}, "projects": {
        project.to_str().ok_or("project path")?: {"mcpServers": {"host": {"command": "host"}}},
        "/home/guest/other": {"mcpServers": {"other": {"command": "other"}}}
    }});
    assert_eq!(
        fixture.run(payload)?,
        json!({"registered": 2, "conflicts": 0})
    );
    let config = fixture.read()?;
    assert_eq!(
        config["projects"][project.to_str().ok_or("project path")?]["allowedTools"],
        json!(["Read"])
    );
    assert_eq!(
        config["projects"]["/home/guest/other"]["mcpServers"]["other"]["command"],
        "other"
    );
    assert_eq!(
        std::fs::read_to_string(&project_file)?,
        "host-project-marker"
    );
    fixture.run(snapshot(json!({})))?;
    let config = fixture.read()?;
    assert_eq!(
        config["projects"][project.to_str().ok_or("project path")?]["mcpServers"],
        json!({"guest": {"command": "guest"}})
    );
    assert_eq!(
        std::fs::read_to_string(project_file)?,
        "host-project-marker"
    );
    Ok(())
}

#[test]
fn custom_absolute_config_directories_work_and_relative_ones_are_rejected() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let fixture = Fixture::new()?;
    let custom = fixture.home.join("custom-claude");
    let body = serde_json::to_vec(&snapshot(json!({"host": {"command": "host"}})))?;
    let mut command = fixture.command();
    command.arg(script()).env("CLAUDE_CONFIG_DIR", &custom);
    let output = run(command, &body)?;
    assert!(output.status.success());
    assert!(custom.join(".claude.json").exists());
    assert!(!fixture.config().exists());
    assert_eq!(mode(&custom)?, 0o700);
    let mut command = fixture.command();
    command.arg(script()).env("CLAUDE_CONFIG_DIR", "relative");
    assert_eq!(run(command, &body)?.status.code(), Some(1));
    assert!(!fixture.home.join("relative").exists());
    let link = fixture.home.join("linked-config");
    symlink(&custom, &link)?;
    let mut command = fixture.command();
    command.arg(script()).env("CLAUDE_CONFIG_DIR", link);
    assert_eq!(run(command, &body)?.status.code(), Some(1));
    Ok(())
}

#[test]
fn invalid_snapshots_and_existing_json_fail_without_modifying_either_file() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let fixture = Fixture::new()?;
    fixture.write(json!({"guestField": "preserved"}))?;
    fixture.run(snapshot(json!({"host": {"command": "host"}})))?;
    let before = std::fs::read(fixture.config())?;
    let ownership = std::fs::read(fixture.cache().join("registration.json"))?;
    for invalid in [
        json!({"version": 2, "mcpServers": {}, "projects": {}}),
        json!({"version": true, "mcpServers": {}, "projects": {}}),
        json!({"version": 1, "mcpServers": [], "projects": {}}),
        json!({"version": 1, "mcpServers": {}, "projects": {"/a/../b": {"mcpServers": {}}}}),
        json!({"version": 1, "mcpServers": {}, "projects": {"relative": {"mcpServers": {}}}}),
        json!({"version": 1, "mcpServers": {"bad": {"command": 4}}, "projects": {}}),
    ] {
        fixture.reject(&serde_json::to_vec(&invalid)?)?;
        assert_eq!(std::fs::read(fixture.config())?, before);
        assert_eq!(
            std::fs::read(fixture.cache().join("registration.json"))?,
            ownership
        );
    }
    fixture.reject(br#"{"version":1,"version":1,"mcpServers":{},"projects":{}}"#)?;
    std::fs::write(fixture.config(), "{ malformed")?;
    fixture.reject(&serde_json::to_vec(&snapshot(json!({})))?)?;
    assert_eq!(std::fs::read_to_string(fixture.config())?, "{ malformed");
    assert_eq!(
        std::fs::read(fixture.cache().join("registration.json"))?,
        ownership
    );
    Ok(())
}

#[test]
fn symlinks_non_regular_files_and_oversized_files_are_rejected_without_reading() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let payload = serde_json::to_vec(&snapshot(json!({"host": {"command": "host"}})))?;
    let fixture = Fixture::new()?;
    let target = fixture.home.join("user-settings");
    std::fs::write(&target, "preserve-me")?;
    symlink(&target, fixture.config())?;
    fixture.reject(&payload)?;
    assert_eq!(std::fs::read_to_string(target)?, "preserve-me");
    std::fs::remove_file(fixture.config())?;
    let mut command = fixture.command();
    command
        .args(["-c", "import os,sys; os.mkfifo(sys.argv[1], 0o600)"])
        .arg(fixture.config());
    assert!(run(command, b"")?.status.success());
    fixture.reject(&payload)?;
    std::fs::remove_file(fixture.config())?;
    std::fs::create_dir(fixture.config())?;
    fixture.reject(&payload)?;
    std::fs::remove_dir(fixture.config())?;
    std::fs::File::create(fixture.config())?.set_len(64 * 1024 * 1024 + 1)?;
    fixture.reject(&payload)?;
    fixture.reject(&vec![b' '; 4 * 1024 * 1024 + 1])?;

    for name in [
        "registration.json",
        "registration-journal.json",
        "registration.lock",
    ] {
        let fixture = Fixture::new()?;
        fixture.write(json!({"guestField": "preserved"}))?;
        let before = std::fs::read(fixture.config())?;
        std::fs::create_dir_all(fixture.cache())?;
        let target = fixture.home.join("do-not-touch");
        std::fs::write(&target, "preserve-me")?;
        symlink(&target, fixture.cache().join(name))?;
        fixture.reject(&payload)?;
        assert_eq!(std::fs::read_to_string(target)?, "preserve-me");
        assert_eq!(std::fs::read(fixture.config())?, before);
    }
    Ok(())
}

#[test]
fn malformed_ownership_or_journal_records_cannot_change_the_claude_configuration() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    for (name, record) in [
        ("registration.json", json!({})),
        (
            "registration.json",
            json!({"version": 2, "configPath": "/x", "mcpServers": {}, "projects": {}}),
        ),
        ("registration-journal.json", json!({})),
        (
            "registration-journal.json",
            json!({"version": 1, "configPath": "/wrong", "before": null, "after": null, "stateBefore": null, "stateAfter": null}),
        ),
    ] {
        let fixture = Fixture::new()?;
        fixture.run(snapshot(json!({"managed": {"command": "initial"}})))?;
        let before = std::fs::read(fixture.config())?;
        let file = fixture.cache().join(name);
        std::fs::write(&file, serde_json::to_vec(&record)?)?;
        let original_record = std::fs::read(&file)?;
        fixture.reject(&serde_json::to_vec(&snapshot(
            json!({"managed": {"command": "replacement"}}),
        ))?)?;
        assert_eq!(std::fs::read(fixture.config())?, before);
        assert_eq!(std::fs::read(file)?, original_record);
    }
    Ok(())
}

const CRASH: &str = r#"
import os, runpy, sys
script, trigger = sys.argv[1:]
namespace = runpy.run_path(script)
globals = namespace['main'].__globals__
original = globals['atomic_write']
def interrupted(folder, name, data, check):
    original(folder, name, data, check)
    if name == trigger:
        os._exit(73)
globals['atomic_write'] = interrupted
sys.argv = [script]
namespace['main']()
"#;

#[test]
fn restarting_after_journal_or_config_commit_recovers_managed_ownership() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    for trigger in [
        "registration-journal.json",
        ".claude.json",
        "registration.json",
    ] {
        let fixture = Fixture::new()?;
        fixture
            .write(json!({"guestField": true, "mcpServers": {"guest": {"command": "guest"}}}))?;
        let body = snapshot(
            json!({"host": {"type": "http", "url": "https://mcp.example.test/",
            "headers": {"X-Test": "private-test-value"}}}),
        );
        let mut command = fixture.command();
        command.arg("-c").arg(CRASH).arg(script()).arg(trigger);
        assert_eq!(
            run(command, &serde_json::to_vec(&body)?)?.status.code(),
            Some(73)
        );
        let journal = std::fs::read_to_string(fixture.cache().join("registration-journal.json"))?;
        assert!(!journal.contains("private-test-value"));
        assert!(!journal.contains("https://mcp.example.test"));
        fixture.run(snapshot(json!({})))?;
        let config = fixture.read()?;
        assert_eq!(config["guestField"], true);
        assert_eq!(config["mcpServers"], json!({"guest": {"command": "guest"}}));
        assert!(!fixture.cache().join("registration-journal.json").exists());
    }
    Ok(())
}

#[test]
fn a_concurrent_claude_writer_is_detected_and_user_changes_win() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let fixture = Fixture::new()?;
    fixture.run(snapshot(json!({"managed": {"command": "initial"}})))?;
    let injection = r#"
import json, os, runpy, sys
script = sys.argv[1]
namespace = runpy.run_path(script)
globals = namespace['main'].__globals__
original = globals['atomic_write']
once = [False]
def concurrent(folder, name, data, check):
    original(folder, name, data, check)
    if name == 'registration-journal.json' and not once[0]:
        once[0] = True
        path = os.path.join(os.environ['HOME'], '.claude.json')
        with open(path) as source:
            value = json.load(source)
        value['concurrentGuestField'] = True
        value['mcpServers']['managed'] = {'command': 'user-edit'}
        with open(path, 'w') as output:
            json.dump(value, output)
globals['atomic_write'] = concurrent
sys.argv = [script]
namespace['main']()
"#;
    let mut command = fixture.command();
    command.arg("-c").arg(injection).arg(script());
    let output = run(
        command,
        &serde_json::to_vec(&snapshot(json!({"managed": {"command": "replacement"}})))?,
    )?;
    assert!(output.status.success());
    assert_eq!(
        counts(&output.stdout)?,
        json!({"registered": 0, "conflicts": 1})
    );
    let config = fixture.read()?;
    assert_eq!(config["concurrentGuestField"], true);
    assert_eq!(config["mcpServers"]["managed"]["command"], "user-edit");
    Ok(())
}

#[test]
fn a_busy_registration_lock_has_a_bounded_wait() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let fixture = Fixture::new()?;
    fixture.write(json!({"guestField": true}))?;
    std::fs::create_dir_all(fixture.cache())?;
    let mut command = fixture.command();
    command.args(["-c", "import fcntl,sys; f=open(sys.argv[1], 'w'); fcntl.flock(f, fcntl.LOCK_EX); print('ready', flush=True); sys.stdin.read()"])
        .arg(fixture.cache().join("registration.lock"));
    let mut holder = spawn_std_child(&mut command)?;
    let mut ready = String::new();
    BufReader::new(holder.stdout.take().ok_or("lock holder stdout")?).read_line(&mut ready)?;
    assert_eq!(ready, "ready\n");
    let started = Instant::now();
    fixture.reject(&serde_json::to_vec(&snapshot(json!({})))?)?;
    assert!(started.elapsed() < Duration::from_secs(7));
    drop(holder.stdin.take());
    wait(&mut holder)?;
    assert_eq!(fixture.read()?["guestField"], true);
    Ok(())
}
