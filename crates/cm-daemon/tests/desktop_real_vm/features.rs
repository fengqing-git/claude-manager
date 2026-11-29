//! What the daemon set up in Linux for Claude Desktop's built-in features, seen while a session
//! is open (docs/claude-desktop.md〈內建功能〉): the Code tab's plugin under
//! `~/.cache/cm-desktop/plugin-*`, our `cm-` entries among the Chat tab's MCP servers, the
//! launcher as the repository has it, and the plugin's environment reaching Claude Desktop.
//! The raw findings go to a file next to the report.

use std::fmt::Write as _;
use std::path::Path;

use cm_client::ConnectOptions;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::linux;
use crate::report::Report;

const LAUNCHER: &str = "/usr/local/libexec/cm/cm-desktop-session";
const PLUGIN_FILES: [&str; 3] = [
    ".claude-plugin/plugin.json",
    ".mcp.json",
    "hooks/hooks.json",
];

/// Claude Desktop's processes (its children too: Electron rewrites the main process's own
/// environment block, so a child such as crashpad shows what it was started with), each with
/// the `CLAUDE_CODE_*` variables it got. The names are put together at run time so the script
/// never matches itself.
const PROCESSES: &str = r#"e="claude"; e="$e-desktop"
for p in /proc/[0-9]*; do
  c=$(tr '\0' ' ' < "$p/cmdline" 2>/dev/null) || continue
  case "$c" in
    *"/usr/lib/$e/"*)
      kind=$(printf '%s' "$c" | grep -o -- '--type=[a-z-]*' | head -n 1)
      [ -n "$kind" ] || kind=$(basename "${c%% *}")
      vars=$(tr '\0' '\n' < "$p/environ" 2>/dev/null | grep '^CLAUDE_CODE_' | tr '\n' ' ')
      printf '%s|%s|%s\n' "${p#/proc/}" "$kind" "$vars";;
  esac
done"#;

pub async fn inspect(options: &ConnectOptions, share: &Path, report: &Report, out: &Path) {
    let mut raw = String::new();
    launcher(options, share, report, &mut raw).await;
    let plugins = plugins(options, share, report, &mut raw).await;
    processes(options, share, report, &plugins, &mut raw).await;
    chat_config(options, share, report, &mut raw).await;
    let _ = std::fs::write(out, raw);
    report.line(format!("Linux findings in {}", out.display()));
}

async fn launcher(options: &ConnectOptions, share: &Path, report: &Report, raw: &mut String) {
    let repository = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cm-instance/src/desktop/cm-desktop-session"),
    )
    .unwrap();
    let expected = hex(&Sha256::digest(&repository));
    let ran = linux::sh(
        options,
        share,
        &format!("sha256sum {LAUNCHER}; stat -c '%a %U %n' {LAUNCHER}"),
    )
    .await;
    let _ = writeln!(raw, "== launcher\n{}\n", ran.output);
    let found = ran.output.split_whitespace().next().unwrap_or_default();
    report.check(
        "the launcher in Linux is the repository's",
        found == expected,
        format!(
            "{} (repository {})",
            ran.output.replace('\n', "; "),
            &expected[..16]
        ),
    );
}

/// The plugin folders, and what each holds.
async fn plugins(
    options: &ConnectOptions,
    share: &Path,
    report: &Report,
    raw: &mut String,
) -> Vec<String> {
    let listing = linux::sh(
        options,
        share,
        r#"c="$HOME/.cache/cm-desktop"; stat -c '%a %U %n' "$c" "$c"/* "$c"/.[!.]* 2>/dev/null; for d in "$c"/plugin-*; do [ -d "$d" ] && echo "dir $d"; done; true"#,
    )
    .await;
    let _ = writeln!(raw, "== ~/.cache/cm-desktop\n{}\n", listing.output);
    let folders: Vec<String> = listing
        .output
        .lines()
        .filter_map(|line| line.strip_prefix("dir "))
        .map(str::to_owned)
        .collect();
    report.line(format!(
        "plugin folders: {}",
        if folders.is_empty() {
            "none".to_owned()
        } else {
            folders.join(", ")
        }
    ));
    for folder in &folders {
        let files = linux::sh(
            options,
            share,
            &format!(
                "cd {} && find . -print0 | xargs -0 stat -c '%a|%F|%n' | sort -t '|' -k 3",
                quote(folder)
            ),
        )
        .await;
        let _ = writeln!(raw, "== {folder}\n{}\n", files.output);
        // Folders 0700, files 0600.
        let is_private = !files.output.is_empty()
            && files.output.lines().all(|line| {
                let mut parts = line.splitn(3, '|');
                match (parts.next(), parts.next()) {
                    (Some(mode), Some("directory")) => mode == "700",
                    (Some(mode), Some(_)) => mode == "600",
                    _ => false,
                }
            });
        report.check(
            "the plugin's folders and files are the user's alone",
            is_private,
            files.output.replace('\n', "; "),
        );
        for file in PLUGIN_FILES {
            let ran = linux::sh(
                options,
                share,
                &format!("cat {}/{file} 2>/dev/null || echo absent", quote(folder)),
            )
            .await;
            let _ = writeln!(raw, "--- {file}\n{}\n", ran.output);
            report.line(format!("  {file}: {}", summarize(file, &ran.output)));
        }
    }
    folders
}

/// Whether the plugin's environment reached Claude Desktop.
async fn processes(
    options: &ConnectOptions,
    share: &Path,
    report: &Report,
    plugins: &[String],
    raw: &mut String,
) {
    let ran = linux::sh(options, share, PROCESSES).await;
    let _ = writeln!(raw, "== claude-desktop processes\n{}\n", ran.output);
    let mut with = Vec::new();
    let mut without = Vec::new();
    for line in ran.output.lines() {
        let mut parts = line.splitn(3, '|');
        let (pid, kind, vars) = (
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
        );
        let dirs = vars
            .split_whitespace()
            .find_map(|var| var.strip_prefix("CLAUDE_CODE_PLUGIN_DIRS="));
        match dirs {
            Some(dirs) => with.push(format!("{pid} {kind}: {dirs}")),
            None => without.push(format!("{pid} {kind}")),
        }
    }
    let shell_prefix = ran.output.contains("CLAUDE_CODE_SHELL_PREFIX=");
    let reached = match plugins.first() {
        Some(folder) => with.iter().any(|line| line.ends_with(folder.as_str())),
        None => with.is_empty(),
    };
    report.check(
        "CLAUDE_CODE_PLUGIN_DIRS reaches Claude Desktop (seen in its children)",
        reached && !ran.output.is_empty(),
        format!(
            "with it: [{}]; without: [{}]; CLAUDE_CODE_SHELL_PREFIX set: {shell_prefix}",
            with.join(", "),
            without.join(", ")
        ),
    );
}

/// Our entries among the Chat tab's MCP servers.
async fn chat_config(options: &ConnectOptions, share: &Path, report: &Report, raw: &mut String) {
    let ran = linux::sh(
        options,
        share,
        r#"f="$HOME/.config/Claude/claude_desktop_config.json"; stat -c '%a %n' "$f" 2>/dev/null; cat "$f" 2>/dev/null || echo absent"#,
    )
    .await;
    let _ = writeln!(raw, "== claude_desktop_config.json\n{}\n", ran.output);
    let json = ran
        .output
        .find('{')
        .and_then(|start| serde_json::from_str::<Value>(&ran.output[start..]).ok());
    let servers = json
        .as_ref()
        .and_then(|json| json.get("mcpServers"))
        .and_then(Value::as_object);
    let Some(servers) = servers else {
        report.line(format!(
            "Chat tab config: no mcpServers ({})",
            ran.output.lines().next().unwrap_or("")
        ));
        return;
    };
    let entries: Vec<String> = servers
        .iter()
        .map(|(name, entry)| {
            let command = entry.get("command").and_then(Value::as_str).unwrap_or("");
            let args: Vec<&str> = entry
                .get("args")
                .and_then(Value::as_array)
                .map(|args| args.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let ours = name.starts_with("cm-")
                && command.ends_with("/cm-mcp")
                && args.first() == Some(&"connect");
            format!(
                "{name}{} → {command} {}",
                if ours { " (ours)" } else { "" },
                args.join(" ")
            )
        })
        .collect();
    let other_keys: Vec<&String> = json
        .as_ref()
        .and_then(Value::as_object)
        .map(|object| object.keys().filter(|key| *key != "mcpServers").collect())
        .unwrap_or_default();
    report.line(format!(
        "Chat tab config ({}): mcpServers [{}]; other keys {other_keys:?}",
        ran.output.lines().next().unwrap_or(""),
        entries.join("; ")
    ));
}

/// One line on a plugin file: its name and engines, its servers, or its hook events.
fn summarize(file: &str, text: &str) -> String {
    if text.trim() == "absent" {
        return "absent".to_owned();
    }
    let Ok(json) = serde_json::from_str::<Value>(text) else {
        return format!("not JSON: {}", text.chars().take(80).collect::<String>());
    };
    match file {
        ".mcp.json" => {
            let servers = json
                .get("mcpServers")
                .or(Some(&json))
                .and_then(Value::as_object)
                .map(|servers| {
                    servers
                        .iter()
                        .map(|(name, entry)| format!("{name} {entry}"))
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default();
            format!("servers: {servers}")
        }
        "hooks/hooks.json" => {
            let hooks = json
                .get("hooks")
                .and_then(Value::as_object)
                .map(|events| {
                    events
                        .iter()
                        .map(|(event, entries)| {
                            let matchers: Vec<String> = entries
                                .as_array()
                                .map(|entries| {
                                    entries
                                        .iter()
                                        .map(|entry| {
                                            entry
                                                .get("matcher")
                                                .and_then(Value::as_str)
                                                .unwrap_or("*")
                                                .to_owned()
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            format!("{event} {matchers:?}")
                        })
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default();
            format!("hooks: {hooks}")
        }
        _ => json.to_string(),
    }
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
