//! Which commands compile, run test suites or install a project's packages
//! (docs/host-builds.md). The rules live in `table.json`, which the build guard in each
//! account's Linux reads too, so this computer and Linux judge a command alike.

mod words;

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

/// The rules as JSON, for the build guard installed in each account's Linux.
pub const TABLE_JSON: &str = include_str!("table.json");

/// How the command line is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    /// `sh`, `bash`, `zsh`: Linux and the Mac.
    Posix,
    /// PowerShell on Windows: backslashes are path separators, not escapes.
    PowerShell,
}

/// Words that start something that keeps running (a development server, a watcher) rather
/// than a build that ends.
const SERVING: &[&str] = &[
    "dev",
    "start",
    "serve",
    "server",
    "runserver",
    "watch",
    "preview",
    "up",
    "--watch",
    "-w",
    "phx.server",
];

/// How deep `sh -c '…'`, `eval` and `npx …` may nest before the rest is ignored.
const MAX_DEPTH: usize = 4;

/// Whether running `line` compiles, runs a test suite or installs a project's packages.
/// A line it cannot read counts as not heavy.
pub fn is_heavy(line: &str, syntax: Syntax) -> bool {
    is_heavy_at(line, syntax, 0)
}

/// Whether `line` starts something that keeps running until stopped, such as a development
/// server or a watcher (`npm run dev`, `cargo watch`, a bare `vite`), rather than a build that
/// ends. This computer runs those at lower priority too, but they hold no build slot.
pub fn keeps_running(line: &str, syntax: Syntax) -> bool {
    words::commands(line, syntax).is_some_and(|commands| {
        commands.iter().any(|words| {
            let program = words.first().map(|word| program_name(word));
            words[1..]
                .iter()
                .any(|word| SERVING.contains(&word.as_str()))
                || (program.as_deref() == Some("vite")
                    && !words[1..]
                        .iter()
                        .any(|word| word == "build" || word == "optimize"))
        })
    })
}

fn is_heavy_at(line: &str, syntax: Syntax, depth: usize) -> bool {
    depth <= MAX_DEPTH
        && words::commands(line, syntax).is_some_and(|commands| {
            commands
                .iter()
                .any(|command| is_heavy_command(command, syntax, depth))
        })
}

#[derive(Debug, Deserialize)]
struct Table {
    programs: HashMap<String, Rule>,
    aliases: HashMap<String, String>,
    wrappers: HashMap<String, Wrapper>,
    shells: HashMap<String, Vec<String>>,
    keywords: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Rule {
    Always(bool),
    Detailed(Box<Detailed>),
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Detailed {
    heavy: Vec<String>,
    light: Option<Vec<String>>,
    bare: bool,
    runs: Vec<String>,
    command: bool,
    nested: HashMap<String, Rule>,
    modules: HashMap<String, Rule>,
    scripts: HashMap<String, Rule>,
    values: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Wrapper {
    values: Vec<String>,
    skip: usize,
}

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    serde_json::from_str(TABLE_JSON).expect("table.json is checked by a unit test")
});

fn is_heavy_command(words: &[String], syntax: Syntax, depth: usize) -> bool {
    let table = &*TABLE;
    let mut at = 0;
    while let Some(word) = words.get(at) {
        if word == "--" || is_assignment(word) || table.keywords.contains(word) {
            at += 1;
            continue;
        }
        let name = program_name(word);
        if let Some(wrapper) = table.wrappers.get(&name) {
            at = after_options(words, at + 1, &wrapper.values) + wrapper.skip;
            continue;
        }
        if let Some(flags) = table.shells.get(&name) {
            let rest = &words[at + 1..];
            return rest
                .iter()
                .position(|word| flags.contains(word))
                .and_then(|flag| rest.get(flag + 1))
                .is_some_and(|script| is_heavy_at(script, syntax, depth + 1));
        }
        if name == "eval" {
            return is_heavy_at(&words[at + 1..].join(" "), syntax, depth + 1);
        }
        return rule_of(&name)
            .is_some_and(|rule| is_heavy_rule(rule, &words[at + 1..], syntax, depth));
    }
    false
}

fn is_heavy_rule(rule: &Rule, arguments: &[String], syntax: Syntax, depth: usize) -> bool {
    if arguments
        .iter()
        .any(|argument| argument == "--help" || argument == "--version")
    {
        return false;
    }
    let rule = match rule {
        Rule::Always(is_heavy) => return *is_heavy,
        Rule::Detailed(rule) => rule,
    };
    if rule.command {
        let at = after_options(arguments, 0, &rule.values);
        return is_heavy_command(&arguments[at.min(arguments.len())..], syntax, depth + 1);
    }
    let mut at = 0;
    while let Some(argument) = arguments.get(at) {
        if argument == "-m" && !rule.modules.is_empty() {
            return arguments
                .get(at + 1)
                .and_then(|module| rule.modules.get(module))
                .is_some_and(|module| {
                    is_heavy_rule(module, &arguments[at + 2..], syntax, depth + 1)
                });
        }
        if argument.starts_with('-') || argument.starts_with('+') {
            at += if rule.values.contains(argument) { 2 } else { 1 };
            continue;
        }
        if let Some(nested) = rule.nested.get(argument) {
            return is_heavy_rule(nested, &arguments[at + 1..], syntax, depth + 1);
        }
        if rule.runs.contains(argument) {
            return is_heavy_command(&arguments[at + 1..], syntax, depth + 1);
        }
        if rule.heavy.contains(argument) {
            return true;
        }
        if let Some(light) = &rule.light {
            return !light.contains(argument);
        }
        return rule
            .scripts
            .get(&program_name(argument))
            .is_some_and(|script| is_heavy_rule(script, &arguments[at + 1..], syntax, depth + 1));
    }
    rule.bare
}

/// The index of the first word from `from` that is not an option or an option's value.
fn after_options(words: &[String], from: usize, values: &[String]) -> usize {
    let mut at = from;
    while let Some(word) = words.get(at) {
        if is_assignment(word) {
            at += 1;
        } else if word.starts_with('-') && word != "-" {
            at += if values.contains(word) { 2 } else { 1 };
        } else {
            break;
        }
    }
    at
}

fn rule_of(name: &str) -> Option<&'static Rule> {
    let table = &*TABLE;
    let known = |name: &str| {
        let name = table.aliases.get(name).map_or(name, String::as_str);
        table.programs.get(name)
    };
    known(name).or_else(|| {
        let base = name.trim_end_matches(|next: char| next.is_ascii_digit() || next == '.');
        let base = base.strip_suffix('-').unwrap_or(base);
        (base.len() < name.len() && !base.is_empty())
            .then(|| known(base))
            .flatten()
    })
}

/// The program a word names: its file name, lowercase, without a Windows program extension.
fn program_name(word: &str) -> String {
    let file = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let lower = file.to_ascii_lowercase();
    for extension in [".exe", ".cmd", ".bat", ".ps1"] {
        if let Some(stem) = lower.strip_suffix(extension) {
            return stem.to_owned();
        }
    }
    lower
}

/// `NAME=value` before a command sets its environment.
fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|next| next.is_ascii_alphanumeric() || next == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases the Linux build guard is held to as well (cm-instance runs them there).
    const CASES_JSON: &str = include_str!("cases.json");

    #[test]
    fn the_table_reads() {
        let table = &*TABLE;
        assert!(table.programs.contains_key("cargo"));
        for target in table.aliases.values() {
            assert!(table.programs.contains_key(target), "alias to {target}");
        }
    }

    #[test]
    fn judges_the_shared_cases() {
        let cases: Vec<(String, bool)> = serde_json::from_str(CASES_JSON).unwrap();
        let wrong: Vec<_> = cases
            .iter()
            .filter(|(line, expected)| is_heavy(line, Syntax::Posix) != *expected)
            .collect();
        assert!(wrong.is_empty(), "misjudged: {wrong:#?}");
    }

    #[test]
    fn reads_powershell_lines() {
        for (line, expected) in [
            (r#"& "C:\Program Files\Rust\cargo.exe" build"#, true),
            (r"cd C:\work\app; npm.cmd ci", true),
            (r".\gradlew.bat assembleDebug", true),
            (r"Get-ChildItem C:\work | Select-Object Name", false),
            (r#"cmd /c "dotnet test""#, true),
            (r"git -C C:\work\app status", false),
        ] {
            assert_eq!(is_heavy(line, Syntax::PowerShell), expected, "{line}");
        }
    }

    #[test]
    fn tells_servers_and_watchers_from_builds_that_end() {
        for line in [
            "npm run dev",
            "pnpm dev",
            "cd app && npm start",
            "vite --port 5173",
            "cargo watch -x test",
            "tsc -w",
            "docker compose up --build",
            "python manage.py runserver",
        ] {
            assert!(keeps_running(line, Syntax::Posix), "{line}");
        }
        for line in [
            "npm run build",
            "cargo test",
            "vite build",
            "pytest",
            "make",
        ] {
            assert!(!keeps_running(line, Syntax::Posix), "{line}");
        }
        assert!(keeps_running(r"npm.cmd run dev", Syntax::PowerShell));
    }

    #[test]
    fn a_question_about_a_tool_is_not_heavy() {
        assert!(!is_heavy("cargo build --help", Syntax::Posix));
        assert!(!is_heavy("make --version", Syntax::Posix));
    }

    #[test]
    fn nesting_has_a_limit() {
        let mut line = "cargo build".to_owned();
        for _ in 0..10 {
            line = format!("sh -c {:?}", line);
        }
        assert!(!is_heavy(&line, Syntax::Posix));
    }
}
