//! `cm-plugin … --progress` run the way a program runs it: the steps, the tools' lines and the
//! compilers' problems on standard error, one JSON object per line, while standard output keeps
//! the report. Builds run a fake `cargo` and `rustc` (shell scripts, so those tests need Unix);
//! no toolchain and no network are needed.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const MANIFEST: &str = r#"{
  "schema": 1,
  "name": "Fake",
  "slug": "fake-plugin",
  "version": "1.0.0",
  "kind": "app",
  "language": "rust",
  "api": "1",
  "summary": { "zh-TW": "測試", "zh-CN": "测试", "en": "A test", "ja": "テスト" },
  "icon": "assets/icon.svg",
  "categories": ["developer-tools"],
  "build": { "rust": { "package": "fake-plugin" } },
  "minApp": "0.1.70"
}"#;
const CARGO_TOML: &str = "[package]\nname = \"fake-plugin\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[workspace]\n\n[dependencies]\nclaude-manager-plugin = { path = \"../../rust/claude-manager-plugin\" }\n";
const CARGO_LOCK: &str = "version = 4\n\n[[package]]\nname = \"claude-manager-plugin\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"fake-plugin\"\nversion = \"0.1.0\"\ndependencies = [\n \"claude-manager-plugin\",\n]\n";

/// A Rust plugin in `sdk/examples/fake` of a temporary SDK that holds only its crate, which the
/// plugin reaches by a path.
struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            dir: tempfile::tempdir().expect("dir"),
        };
        let crate_toml = "[package]\nname = \"claude-manager-plugin\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
        fixture.write("sdk/rust/claude-manager-plugin/Cargo.toml", crate_toml);
        fixture.write(
            "sdk/rust/claude-manager-plugin/src/lib.rs",
            "pub fn api() {}\n",
        );
        let plugin = "sdk/examples/fake";
        fixture.write(&format!("{plugin}/cm-plugin.json"), MANIFEST);
        fixture.write(&format!("{plugin}/Cargo.toml"), CARGO_TOML);
        fixture.write(&format!("{plugin}/Cargo.lock"), CARGO_LOCK);
        fixture.write(&format!("{plugin}/src/lib.rs"), "pub fn f() {}\n");
        fixture.write(
            &format!("{plugin}/assets/icon.svg"),
            "<svg xmlns='http://www.w3.org/2000/svg'><path d='M0 0h16'/></svg>",
        );
        fixture
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.dir.path().join(path);
        fs::create_dir_all(full.parent().expect("parent")).expect("dirs");
        fs::write(full, text).expect("write");
    }

    fn sdk(&self) -> PathBuf {
        self.dir.path().join("sdk")
    }

    fn plugin(&self) -> PathBuf {
        self.sdk().join("examples/fake")
    }

    /// Where commands write: outside the plugin.
    fn out(&self) -> PathBuf {
        self.dir.path().join("out")
    }

    /// cm-plugin `command` on the plugin with the SDK and `more` arguments; the fake tools in
    /// `tools` come first on `PATH`.
    fn run(&self, command: &str, more: &[&str], tools: Option<&Path>) -> Output {
        let mut cm_plugin = Command::new(env!("CARGO_BIN_EXE_cm-plugin"));
        cm_plugin
            .arg(command)
            .arg(self.plugin())
            .arg("--sdk")
            .arg(self.sdk())
            .args(more.iter().map(OsStr::new));
        if let Some(tools) = tools {
            cm_plugin.env("PATH", format!("{}:/usr/bin:/bin", tools.display()));
        }
        cm_plugin.output().expect("cm-plugin runs")
    }
}

/// The events, every line of standard error being one.
fn events(output: &Output) -> Vec<Value> {
    let text = String::from_utf8(output.stderr.clone()).expect("UTF-8");
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{line}: {error}")))
        .collect()
}

/// The steps' starts and ends: `check start`, `check end true`.
fn steps(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter(|event| event["event"] == "start" || event["event"] == "end")
        .map(|event| {
            let ok = event
                .get("ok")
                .map(|ok| format!(" {ok}"))
                .unwrap_or_default();
            format!("{} {}{ok}", text(&event["step"]), text(&event["event"]))
        })
        .collect()
}

fn text(value: &Value) -> &str {
    value.as_str().expect("a string")
}

/// Standard output: the report, one JSON object and nothing else.
fn report(output: &Output) -> Value {
    let text = String::from_utf8(output.stdout.clone()).expect("UTF-8");
    let mut values = serde_json::Deserializer::from_str(&text).into_iter::<Value>();
    let report = values.next().expect("a report").expect("JSON");
    assert!(values.next().is_none(), "{text}");
    assert!(report.is_object(), "{text}");
    report
}

/// Every event has the format, ends carry whole milliseconds, steps never overlap and every
/// other event belongs to the step that is running.
fn assert_well_formed(events: &[Value]) {
    let mut running: Option<&str> = None;
    for event in events {
        assert_eq!(event["progress"], 1, "{event}");
        let step = text(&event["step"]);
        match text(&event["event"]) {
            "start" => {
                assert_eq!(running, None, "{event}");
                running = Some(step);
            }
            "end" => {
                assert_eq!(running, Some(step), "{event}");
                assert!(event["ms"].is_u64() && event["ok"].is_boolean(), "{event}");
                running = None;
            }
            "line" | "diagnostic" => assert_eq!(running, Some(step), "{event}"),
            other => panic!("{other}"),
        }
    }
    assert_eq!(running, None);
}

#[test]
fn the_source_command_reports_its_check_and_zip_steps() {
    let fixture = Fixture::new();
    let out = fixture.out();
    let out = out.to_str().expect("UTF-8");
    let output = fixture.run("source", &["--json", "--progress", "--out", out], None);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("{\"progress\":1,\"step\":\"check\",\"event\":\"start\"}\n"),
        "{stderr}"
    );
    let events = events(&output);
    assert_well_formed(&events);
    assert_eq!(
        steps(&events),
        [
            "check start",
            "check end true",
            "pack start",
            "pack end true"
        ]
    );
    let report = report(&output);
    assert_eq!(report["command"], "source");
    assert_eq!(report["ok"], true, "{report:#}");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn the_report_is_the_same_with_and_without_progress() {
    let fixture = Fixture::new();
    let out = fixture.out();
    let out = out.to_str().expect("UTF-8");
    let plain = fixture.run("source", &["--json", "--out", out], None);
    let with_progress = fixture.run("source", &["--json", "--progress", "--out", out], None);
    assert!(plain.stderr.is_empty());
    assert!(!with_progress.stderr.is_empty());
    assert_eq!(plain.stdout, with_progress.stdout);
    assert_eq!(plain.status.code(), with_progress.status.code());
}

#[test]
fn a_check_that_fails_ends_its_step_and_nothing_else_runs() {
    let fixture = Fixture::new();
    fixture.write("sdk/examples/fake/cm-plugin.json", "{}");
    let output = fixture.run("pack", &["--json", "--progress"], None);
    let events = events(&output);
    assert_well_formed(&events);
    assert_eq!(steps(&events), ["check start", "check end false"]);
    assert_eq!(report(&output)["ok"], false);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn the_report_is_in_the_language_asked_for() {
    let fixture = Fixture::new();
    let manifest = MANIFEST.replace(
        r#""name": "Fake","#,
        r#""name": "Fake", "names": { "zh-CN": "假插件", "fr": "Faux" },"#,
    );
    fixture.write("sdk/examples/fake/cm-plugin.json", &manifest);
    let message = |lang: &str| {
        let output = fixture.run("check", &["--json", "--lang", lang], None);
        let report = report(&output);
        assert_eq!(report["ok"], false, "{report:#}");
        let problems = report["problems"].as_array().expect("problems");
        let names = problems
            .iter()
            .find(|problem| problem["code"] == "unknown_locale")
            .unwrap_or_else(|| panic!("{report:#}"));
        assert_eq!(names["path"], "/names");
        text(&names["message"]).to_owned()
    };
    let english = message("en");
    assert!(
        english.contains("languages other than") && english.contains("fr"),
        "{english}"
    );
    let chinese = message("zh-CN");
    assert!(
        chinese.contains("请删除其他的") && chinese.contains("fr"),
        "{chinese}"
    );
    assert!(message("zh-Hant").contains("請刪除其他的"));
    assert_eq!(
        message("ja"),
        english,
        "English where cm-plugin has no words"
    );
}

/// A fake `rustc` of the pinned version, and a `cargo` that downloads nothing and fails the
/// build with rustc's problems as cargo renders them.
#[cfg(unix)]
fn fake_tools(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let rust = cm_plugin_cli::toolchain::RUST;
    let rustc = format!(
        "#!/bin/sh\ncase \"$1\" in\n  -vV) printf 'rustc {rust} (fake)\\nrelease: {rust}\\n' ;;\n  --print) cd \"$(dirname \"$0\")\" && pwd ;;\n  *) exit 1 ;;\nesac\n"
    );
    let cargo = format!(
        r#"#!/bin/sh
case "$1" in
  -V) echo 'cargo {rust} (fake)' ;;
  fetch) echo '    Updating crates.io index' >&2 ;;
  vendor)
    for last; do :; done
    mkdir -p "$last"
    echo '   Vendoring 0 crates' >&2 ;;
  build)
    cat >&2 <<'EOF'
   Compiling claude-manager-plugin v0.1.0 (/cm-plugin/source/cm-sdk/rust/claude-manager-plugin)
   Compiling fake-plugin v0.1.0 (/cm-plugin/source)
warning: unused variable: `count`
 --> /cm-plugin/source/src/lib.rs:2:9
  |
2 |     let count = 1;
  |         ^^^^^ help: if this is intentional, prefix it with an underscore: `_count`
  |
  = note: `#[warn(unused_variables)]` on by default

error[E0308]: mismatched types
  --> src/lib.rs:12:5
   |
12 |     "text"
   |     ^^^^^^ expected `u32`, found `&str`

error: a problem in the SDK
 --> cm-sdk/rust/claude-manager-plugin/src/lib.rs:1:1

error: a problem in a dependency
 --> /cm-plugin/registry/serde-1.0.228/src/lib.rs:1:1

error: could not compile `fake-plugin` (lib) due to 3 previous errors; 1 warning emitted
EOF
    exit 101 ;;
  *) exit 1 ;;
esac
"#
    );
    let tools = dir.join("tools");
    fs::create_dir_all(&tools).expect("dir");
    for (name, script) in [("rustc", rustc), ("cargo", cargo)] {
        let path = tools.join(name);
        fs::write(&path, script).expect("write");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    tools
}

#[cfg(unix)]
#[test]
fn a_build_reports_its_download_the_tools_lines_and_the_compilers_problems() {
    use serde_json::json;

    let fixture = Fixture::new();
    let tools = fake_tools(fixture.dir.path());
    let output = fixture.run("build", &["--json", "--progress"], Some(&tools));
    let events = events(&output);
    assert_well_formed(&events);
    assert_eq!(
        steps(&events),
        [
            "check start",
            "check end true",
            "fetch start",
            "fetch end true",
            "build start",
            "build end false",
        ]
    );
    let lines: Vec<(&str, &str)> = events
        .iter()
        .filter(|event| event["event"] == "line")
        .map(|event| (text(&event["step"]), text(&event["text"])))
        .collect();
    assert_eq!(
        lines[..2],
        [
            ("fetch", "    Updating crates.io index"),
            ("fetch", "   Vendoring 0 crates"),
        ]
    );
    assert!(
        lines.contains(&("build", "error[E0308]: mismatched types")),
        "{lines:?}"
    );
    assert!(lines.contains(&("build", "")), "{lines:?}");

    let sdk_file = fs::canonicalize(fixture.sdk())
        .expect("sdk")
        .join("rust/claude-manager-plugin/src/lib.rs");
    let sdk_file = sdk_file.to_str().expect("UTF-8");
    let found: Vec<Value> = events
        .iter()
        .filter(|event| event["event"] == "diagnostic")
        .cloned()
        .collect();
    assert_eq!(
        found,
        [
            json!({"progress": 1, "step": "build", "event": "diagnostic", "severity": "warning",
                   "message": "unused variable: `count`",
                   "file": "src/lib.rs", "line": 2, "column": 9}),
            json!({"progress": 1, "step": "build", "event": "diagnostic", "severity": "error",
                   "message": "mismatched types", "file": "src/lib.rs", "line": 12, "column": 5}),
            json!({"progress": 1, "step": "build", "event": "diagnostic", "severity": "error",
                   "message": "a problem in the SDK", "file": sdk_file, "line": 1, "column": 1}),
            json!({"progress": 1, "step": "build", "event": "diagnostic", "severity": "error",
                   "message": "a problem in a dependency"}),
        ]
    );

    let report = report(&output);
    assert_eq!(report["command"], "build");
    assert_eq!(report["error"]["code"], "build_failed", "{report:#}");
    assert_eq!(output.status.code(), Some(1));
}

#[cfg(unix)]
#[test]
fn a_download_that_fails_ends_the_command_before_the_build() {
    let fixture = Fixture::new();
    let tools = fake_tools(fixture.dir.path());
    let cargo = tools.join("cargo");
    let script = fs::read_to_string(&cargo).expect("cargo");
    let failing = script.replace(
        "fetch) echo '    Updating crates.io index' >&2 ;;",
        "fetch) echo 'error: no network' >&2; exit 101 ;;",
    );
    assert_ne!(failing, script);
    fs::write(&cargo, failing).expect("write");
    let output = fixture.run("build", &["--json", "--progress"], Some(&tools));
    let events = events(&output);
    assert_well_formed(&events);
    assert_eq!(
        steps(&events),
        [
            "check start",
            "check end true",
            "fetch start",
            "fetch end false"
        ]
    );
    assert_eq!(report(&output)["ok"], false);
    assert_eq!(output.status.code(), Some(3));
}

#[cfg(unix)]
#[test]
fn the_fetch_command_reports_its_download() {
    let fixture = Fixture::new();
    let tools = fake_tools(fixture.dir.path());
    let into = fixture.out();
    let into = into.to_str().expect("UTF-8");
    let output = fixture.run(
        "fetch",
        &["--into", into, "--json", "--progress"],
        Some(&tools),
    );
    let events = events(&output);
    assert_well_formed(&events);
    assert_eq!(
        steps(&events),
        [
            "check start",
            "check end true",
            "fetch start",
            "fetch end true"
        ]
    );
    assert_eq!(report(&output)["ok"], true);
}

#[cfg(unix)]
#[test]
fn with_progress_the_tools_output_comes_only_as_events() {
    let fixture = Fixture::new();
    let tools = fake_tools(fixture.dir.path());
    let human = fixture.run("build", &["--progress"], Some(&tools));
    let events = events(&human);
    assert_well_formed(&events);
    assert!(!human.stdout.is_empty());
    assert_eq!(human.status.code(), Some(1));

    // Without it, people see the tools' output as it comes, as before.
    let plain = fixture.run("build", &[], Some(&tools));
    let shown = String::from_utf8_lossy(&plain.stderr);
    assert!(
        shown.contains("\nerror[E0308]: mismatched types\n"),
        "{shown}"
    );
    assert!(!shown.contains("\"progress\""), "{shown}");
}
