//! One Markdown file of an account-level plugin, checked before an account's Claude Code loads
//! it. Claude Code acts on some Markdown by itself: `!` before a backtick and a code block opened
//! with ```` ```! ```` run a shell command as the account's user, `@` before a path reads that
//! file into the conversation, and front matter can grant tools without asking
//! (`allowed-tools`) or run programs (`hooks`). It does so inside code blocks too, so these are
//! refused wherever they appear; front matter takes only the fields listed here.

use thiserror::Error;

use super::untrusted::{is_hidden, is_stray_control};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A skill's `SKILL.md`.
    Skill,
    /// Another Markdown file of a skill, which Claude reads when the skill points to it.
    SkillFile,
    Command,
    Agent,
}

/// Fields of a skill's or a command's front matter that only describe it, pick when it is used
/// or which model runs it. Not among them: `allowed-tools` (tools without asking), `hooks`
/// and `shell` (programs), and fields Claude Code does not document.
const SKILL_FIELDS: &[&str] = &[
    "name",
    "description",
    "when_to_use",
    "argument-hint",
    "arguments",
    "disable-model-invocation",
    "user-invocable",
    "disallowed-tools",
    "model",
    "effort",
    "context",
    "agent",
    "background",
    "paths",
    "metadata",
    "license",
    "compatibility",
];

/// Fields of an agent's front matter that describe it or narrow what it may use. Not among
/// them: `permissionMode`, `mcpServers`, `hooks`, `memory` (writes without asking),
/// `omitClaudeMd` (would skip the person's own instructions) and undocumented fields.
const AGENT_FIELDS: &[&str] = &[
    "name",
    "description",
    "tools",
    "disallowedTools",
    "model",
    "effort",
    "maxTurns",
    "autoCompactWindow",
    "skills",
    "background",
    "isolation",
    "color",
];

/// Why a file was refused; lines count from 1.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum Refusal {
    #[error("line {0} has a control or invisible character")]
    Hidden(usize),
    #[error("line {0} would run a shell command (`!` before a backtick)")]
    Shell(usize),
    #[error("line {0} opens a code block that would run in the shell (```! or ~~~!)")]
    ShellBlock(usize),
    #[error("line {0} has an @ mention, which would read a file into the conversation")]
    Mention(usize),
    #[error("the front matter is not closed with a line of ---")]
    Unclosed,
    #[error("front matter line {0} is not a plain `name: value` field")]
    Unreadable(usize),
    #[error("the front matter field `{0}` is not allowed")]
    Field(String),
}

pub(crate) fn check(kind: Kind, text: &str) -> Result<(), Refusal> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    for (index, line) in lines.iter().enumerate() {
        check_line(index + 1, line)?;
    }
    let fields = match kind {
        Kind::Skill | Kind::Command => SKILL_FIELDS,
        Kind::Agent => AGENT_FIELDS,
        // Claude Code never reads its front matter.
        Kind::SkillFile => return Ok(()),
    };
    check_front_matter(&lines, fields)
}

fn check_line(number: usize, line: &str) -> Result<(), Refusal> {
    if line
        .chars()
        .any(|character| is_hidden(character) || is_stray_control(character) || character == '\r')
    {
        return Err(Refusal::Hidden(number));
    }
    if line.contains("!`") {
        return Err(Refusal::Shell(number));
    }
    if opens_shell_block(line) {
        return Err(Refusal::ShellBlock(number));
    }
    if has_mention(line) {
        return Err(Refusal::Mention(number));
    }
    Ok(())
}

/// Three or more backticks or tildes, then `!`: anywhere in the line, in a list or a quote too.
fn opens_shell_block(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let fence = bytes[index];
        if fence != b'`' && fence != b'~' {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && bytes[index] == fence {
            index += 1;
        }
        if index - start < 3 {
            continue;
        }
        let rest = line[index..].trim_start_matches([' ', '\t']);
        if rest.starts_with('!') {
            return true;
        }
    }
    false
}

/// An `@` with something right after it that does not follow a word, as in an e-mail address:
/// Claude Code would take what follows for a file to read.
fn has_mention(line: &str) -> bool {
    let mut previous: Option<char> = None;
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '@' {
            let is_followed = characters.peek().is_some_and(|next| !next.is_whitespace());
            let is_after_word = previous.is_some_and(|before| {
                before.is_ascii_alphanumeric() || matches!(before, '.' | '_' | '-' | '+' | '%')
            });
            if is_followed && !is_after_word {
                return true;
            }
        }
        previous = Some(character);
    }
    false
}

/// Front matter starts at the first line with text when that line is `---` and ends at the
/// next line that is exactly `---`. Each field starts at the line's start; indented lines,
/// `- ` items and comments belong to the field above them.
fn check_front_matter(lines: &[&str], fields: &[&str]) -> Result<(), Refusal> {
    let Some(start) = lines.iter().position(|line| !line.trim().is_empty()) else {
        return Ok(());
    };
    if lines[start].trim() != "---" {
        return Ok(());
    }
    let mut has_field = false;
    for (index, line) in lines.iter().enumerate().skip(start + 1) {
        let number = index + 1;
        if *line == "---" {
            return Ok(());
        }
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t', '-']) {
            if !has_field {
                return Err(Refusal::Unreadable(number));
            }
            continue;
        }
        let name = field_name(line).ok_or(Refusal::Unreadable(number))?;
        if !fields.contains(&name) {
            return Err(Refusal::Field(name.to_owned()));
        }
        has_field = true;
    }
    Err(Refusal::Unclosed)
}

/// `name` of a `name: value` line (or `name:` alone): letters, digits, `_` and `-`.
fn field_name(line: &str) -> Option<&str> {
    let end = line.find(':')?;
    let name = line[..end].trim_end_matches([' ', '\t']);
    let after = &line[end + 1..];
    let is_name = !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'));
    let is_separated = after.is_empty() || after.starts_with([' ', '\t']);
    (is_name && is_separated).then_some(name)
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
