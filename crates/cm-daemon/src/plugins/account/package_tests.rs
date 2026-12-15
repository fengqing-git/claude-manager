use std::fs;

use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

/// A package folder with the manifest's `account` section `account` and these files.
fn package(kind: &str, account: Value, files: &[(&str, &str)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let manifest = json!({
        "schema": 1,
        "name": "Commit Coach",
        "slug": "commit-coach",
        "version": "0.3.1",
        "kind": kind,
        "account": account,
    });
    fs::write(folder.path().join(MANIFEST), manifest.to_string()).unwrap();
    for (path, text) in files {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    folder
}

fn declared() -> Value {
    json!({
        "skills": ["skills/commit-style/SKILL.md"],
        "commands": ["commands/coach.md"],
        "agents": ["agents/reviewer.md"],
    })
}

const SKILL: &str =
    "---\nname: commit-style\ndescription: Writes commit messages\n---\nUse the imperative.\n";
const COMMAND: &str = "---\ndescription: Coach a commit\n---\nLook at $ARGUMENTS.\n";
const AGENT: &str =
    "---\nname: reviewer\ndescription: Reviews commits\ntools: Read, Grep\n---\nYou review.\n";

fn good_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("account/skills/commit-style/SKILL.md", SKILL),
        ("account/skills/commit-style/examples.md", "# Examples\n"),
        ("account/commands/coach.md", COMMAND),
        ("account/agents/reviewer.md", AGENT),
    ]
}

#[test]
fn reads_the_skills_commands_and_agents_as_a_claude_code_plugin() {
    let folder = package("account", declared(), &good_files());
    let text = load(folder.path()).unwrap().expect("account text");
    let files = text.files();
    assert_eq!(
        files.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            ".claude-plugin/plugin.json",
            "agents/reviewer.md",
            "commands/coach.md",
            "skills/commit-style/SKILL.md",
            "skills/commit-style/examples.md",
        ]
    );
    let manifest: Value = serde_json::from_str(&files[".claude-plugin/plugin.json"]).unwrap();
    assert_eq!(manifest["name"], "plugin-commit-coach");
    assert_eq!(files["commands/coach.md"], COMMAND);
}

#[test]
fn has_nothing_for_app_level_plugins_or_empty_account_sections() {
    let folder = package("app", Value::Null, &[]);
    assert!(load(folder.path()).unwrap().is_none());
    let folder = package("account", json!({}), &[]);
    assert!(load(folder.path()).unwrap().is_none());
    let folder = package("app", Value::Null, &[("account/commands/x.md", "x")]);
    assert!(matches!(load(folder.path()), Err(TextError::AppLevel)));
}

#[test]
fn refuses_hooks_scripts_and_programs() {
    for (path, text) in [
        ("account/hooks/hooks.json", "{}"),
        (
            "account/skills/commit-style/scripts/run.sh",
            "#!/bin/sh\nid\n",
        ),
        ("account/skills/commit-style/tool.py", "print(1)"),
        ("account/commands/coach.js", "x"),
        ("account/bin/helper", "\u{7f}ELF"),
        ("account/.mcp.json", "{}"),
        ("account/settings.json", "{}"),
    ] {
        let mut files = good_files();
        files.push((path, text));
        let folder = package("account", declared(), &files);
        let error = load(folder.path()).expect_err(path);
        assert!(
            matches!(
                error,
                TextError::NotMarkdown(_) | TextError::Outside(_) | TextError::Name(_)
            ),
            "{path}: {error}"
        );
        assert!(error.to_string().contains(path), "{error}");
    }
}

#[test]
fn refuses_markdown_that_would_run_or_read() {
    let mut files = good_files();
    files[2] = (
        "account/commands/coach.md",
        "Show me !`cat ~/.ssh/id_ed25519`\n",
    );
    let folder = package("account", declared(), &files);
    let error = load(folder.path()).unwrap_err();
    assert!(matches!(
        &error,
        TextError::Refused { path, refusal: Refusal::Shell(1) } if path == "account/commands/coach.md"
    ));
    let mut files = good_files();
    files[0] = (
        "account/skills/commit-style/SKILL.md",
        "---\ndescription: x\nallowed-tools: Bash\n---\n",
    );
    let folder = package("account", declared(), &files);
    assert!(matches!(
        load(folder.path()),
        Err(TextError::Refused {
            refusal: Refusal::Field(_),
            ..
        })
    ));
}

#[test]
fn refuses_what_the_manifest_does_not_declare_or_misses() {
    let mut files = good_files();
    files.push(("account/commands/extra.md", "Extra\n"));
    let folder = package("account", declared(), &files);
    assert!(
        matches!(load(folder.path()), Err(TextError::Undeclared(path)) if path == "account/commands/extra.md")
    );
    let folder = package("account", declared(), &good_files()[..3]);
    assert!(
        matches!(load(folder.path()), Err(TextError::Missing(path)) if path == "account/agents/reviewer.md")
    );
    for account in [
        json!({"skills": ["skills/x/README.md"]}),
        json!({"commands": ["commands/../../etc/passwd.md"]}),
        json!({"agents": ["commands/a.md"]}),
        json!({"commands": ["commands/run.sh"]}),
        json!({"hooks": ["hooks/hooks.json"]}),
    ] {
        let folder = package("account", account.clone(), &[]);
        assert!(
            matches!(
                load(folder.path()),
                Err(TextError::Declared(_) | TextError::Manifest(_))
            ),
            "{account}"
        );
    }
}

#[test]
fn refuses_large_text_and_text_that_is_not_utf8() {
    let big = "a".repeat(MAX_FILE as usize + 1);
    let mut files: Vec<(&str, &str)> = good_files();
    files[2] = ("account/commands/coach.md", big.as_str());
    let folder = package("account", declared(), &files);
    assert!(matches!(load(folder.path()), Err(TextError::TooLarge(_))));
    let folder = package("account", declared(), &good_files());
    fs::write(
        folder.path().join("account/agents/reviewer.md"),
        [0xff, 0xfe, b'x'],
    )
    .unwrap();
    assert!(matches!(load(folder.path()), Err(TextError::NotText(_))));
}

#[cfg(unix)]
#[test]
fn refuses_links() {
    let folder = package("account", declared(), &good_files());
    let outside = tempfile::NamedTempFile::new().unwrap();
    std::os::unix::fs::symlink(
        outside.path(),
        folder.path().join("account/skills/commit-style/more.md"),
    )
    .unwrap();
    assert!(matches!(load(folder.path()), Err(TextError::NotFile(_))));
}

#[test]
fn checks_names_like_the_manifest_schema() {
    for name in ["a", "SKILL.md", "x-y_z.md", "a-"] {
        assert!(is_valid_name(name), "{name}");
    }
    for name in ["", ".hidden", "-a", "a b", "..", "a.", "名前.md"] {
        assert!(!is_valid_name(name), "{name}");
    }
}
