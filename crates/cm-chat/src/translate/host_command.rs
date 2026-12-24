//! A command on the person's computer that the CLI waits for no longer, and how it left in the
//! end. To the CLI a call to a server is completed once that answered, whatever the answer is:
//! how the command left is in the first words of it (`cm-hostctl`, `tools/shell.rs`). The desktop
//! reads the same words (`tools/hostCommand.ts`), and `hostCommand.cases.json` beside that holds
//! both to one rule.

use cm_chat_proto::TaskEnd;

/// The computer's tools that run a command, as the CLI's line on a task names them.
pub const HOST_RUN: &str = "host/run";
pub const HOST_JOB_START: &str = "host/job_start";

/// Left with 1, these found nothing or found a difference: an answer, not a failure.
const LOOKS: [&str; 14] = [
    "grep", "egrep", "fgrep", "pgrep", "rg", "ag", "findstr", "diff", "cmp", "test", "[", "which",
    "git grep", "git diff",
];
/// These only set the scene for such a look or show something before it: a 1 is hardly theirs.
const PASSES: [&str; 29] = [
    "cd",
    "pushd",
    "popd",
    "pwd",
    "echo",
    "printf",
    "export",
    "unset",
    "set",
    "source",
    ".",
    ":",
    "true",
    "sleep",
    "date",
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "sort",
    "uniq",
    "tee",
    "git log",
    "git show",
    "git status",
    "git branch",
    "git rev-parse",
    "git ls-files",
];

/// The task a call goes on as, by the CLI's word that it waits for the call no longer.
pub fn moved_to_task(said: &str) -> Option<&str> {
    let (_, said) = said.strip_prefix("MCP tool \"")?.split_once('"')?;
    let (waited, task) = said
        .lines()
        .next()?
        .split_once(" was moved to the background as task ")?;
    if !waited.is_empty() && !waited.starts_with(" is still running after ") {
        return None;
    }
    let is_named = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_');
    let task = &task[..task.find(|letter| !is_named(letter)).unwrap_or(task.len())];
    (!task.is_empty()).then_some(task)
}

/// The server and the tool of `MCP task k1 (host/run) completed.`
pub fn ended_server_tool(summary: &str) -> Option<&str> {
    let (_, named) = summary.strip_prefix("MCP task ")?.split_once(" (")?;
    Some(named.split_once(')')?.0)
}

/// How a command left, by the first words of its answer; `with_one` is what the exit code 1 says
/// of it ([`left_with_one`]). `Unknown` where the answer does not tell.
pub fn how_it_left(answer: &str, with_one: TaskEnd) -> TaskEnd {
    let answer = own_words(answer);
    if answer.starts_with("killed by signal") || answer.starts_with("timed out after") {
        return TaskEnd::Failed;
    }
    let code = answer
        .strip_prefix("exit code ")
        .and_then(|rest| rest.split_whitespace().next()?.parse::<i64>().ok());
    match code {
        Some(0) => TaskEnd::Done,
        Some(1) => with_one,
        Some(_) => TaskEnd::Failed,
        None => TaskEnd::Unknown,
    }
}

/// The computer's own words, also where the CLI put a long answer in a file and gives its start.
fn own_words(answer: &str) -> &str {
    let answer = answer.trim_start();
    answer
        .strip_prefix("<persisted-output>\nOutput too large")
        .and_then(|cut| cut.split_once("\n\nPreview"))
        .and_then(|(_, preview)| preview.split_once('\n'))
        .map_or(answer, |(_, words)| words)
}

/// What the exit code 1 says of a command line. Where the last thing it ran only looks, nothing
/// was found: `Done`. `Unknown` where a program before that may have left with it: then nobody
/// can tell whose it is.
pub fn left_with_one(command: &str) -> TaskEnd {
    let line = without_quotes(command);
    let parts = parts_of(&line);
    let Some((last, before)) = parts.split_last() else {
        return TaskEnd::Failed;
    };
    if !LOOKS.contains(&program(last.words).as_str()) {
        return TaskEnd::Failed;
    }
    let sets = |option: &str, letter: Option<char>| {
        before.iter().any(|part| {
            let mut words = part.words.split_whitespace();
            words.next() == Some("set")
                && words.any(|word| {
                    let short = word.strip_prefix('-').unwrap_or_default();
                    word == option || letter.is_some_and(|letter| short.contains(letter))
                })
        })
    };
    let ends_at_once = sets("errexit", Some('e'));
    let ends_with_any = sets("pipefail", None);
    for part in before.iter().rev() {
        let is_theirs = match part.then {
            Then::Piped => ends_with_any,
            Then::Joined => true,
            Then::Next if ends_at_once => true,
            Then::Next => break,
        };
        let program = program(part.words);
        let is_told = LOOKS.contains(&program.as_str()) || PASSES.contains(&program.as_str());
        if is_theirs && !is_told {
            return TaskEnd::Unknown;
        }
    }
    TaskEnd::Done
}

/// What stands between a command and the next one.
#[derive(Clone, Copy)]
enum Then {
    /// `|`: the last one's exit code is the line's.
    Piped,
    /// `&&` and `||`: the line may leave with this one's.
    Joined,
    /// `;`, `&` and the end of the line.
    Next,
}

struct Part<'a> {
    words: &'a str,
    then: Then,
}

/// The commands of a line without quotes, in order.
fn parts_of(line: &str) -> Vec<Part<'_>> {
    let is_operator = |letter: char| matches!(letter, '|' | '&' | ';' | '\n');
    let is_around = |letter: char| letter.is_whitespace() || "(){}".contains(letter);
    let mut parts = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let words = &rest[..rest.find(is_operator).unwrap_or(rest.len())];
        let after = &rest[words.len()..];
        let operator = &after[..after.find(|c| !is_operator(c)).unwrap_or(after.len())];
        rest = &after[operator.len()..];
        let words = words.trim_matches(is_around);
        if !words.is_empty() {
            let then = match operator.trim() {
                "|" | "|&" => Then::Piped,
                "&&" | "||" => Then::Joined,
                _ => Then::Next,
            };
            parts.push(Part { words, then });
        }
    }
    parts
}

/// A command line with each quoted text and each command inside another as one letter, without
/// comments, and without the `&` and `|` that only say where an output goes.
fn without_quotes(command: &str) -> String {
    let mut line = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(letter) = rest.chars().next() {
        let after = &rest[letter.len_utf8()..];
        let is_word_start = line
            .chars()
            .next_back()
            .is_none_or(|before| before.is_whitespace() || ";&|()".contains(before));
        rest = match letter {
            '\'' | '"' | '`' => match quote_end(after, letter) {
                Some(end) => {
                    line.push('q');
                    &after[end..]
                }
                None => {
                    line.push(letter);
                    after
                }
            },
            '\\' => {
                let escaped = after.chars().next();
                line.push(if escaped == Some('\n') { ' ' } else { 'q' });
                &after[escaped.map_or(0, char::len_utf8)..]
            }
            '#' if is_word_start => &after[after.find('\n').unwrap_or(after.len())..],
            '&' | '|' if line.ends_with('>') => after,
            '&' if after.starts_with('>') => after,
            ')' => {
                match line.rfind('(') {
                    Some(open)
                        if !line[open..].contains(')')
                            && line[..open].ends_with(['$', '<', '>']) =>
                    {
                        line.truncate(open - 1);
                        line.push('q');
                    }
                    _ => line.push(letter),
                }
                after
            }
            _ => {
                line.push(letter);
                after
            }
        };
    }
    line
}

/// Just past the quote that closes the one `text` follows; none when nothing does.
fn quote_end(text: &str, quote: char) -> Option<usize> {
    let mut is_escaped = false;
    text.char_indices().find_map(|(at, letter)| {
        if is_escaped {
            is_escaped = false;
            return None;
        }
        is_escaped = quote != '\'' && letter == '\\';
        (letter == quote).then_some(at + 1)
    })
}

/// The program that `words` run, by its name alone; of git, with what it is told to do. Empty
/// where they only set variables.
fn program(words: &str) -> String {
    let is_setting = |word: &&str| {
        word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let mut words = words.split_whitespace().skip_while(is_setting);
    let path = words.next().unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or(path);
    if name != "git" {
        return name.to_owned();
    }
    while let Some(word) = words.next() {
        match word {
            // Each is given one word more.
            "-C" | "-c" => drop(words.next()),
            _ if word.starts_with('-') => {}
            _ => return format!("git {word}"),
        }
    }
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the desktop's own tests are held to as well.
    const CASES: &str = include_str!(
        "../../../../apps/desktop/src/features/claudeChat/tools/hostCommand.cases.json"
    );

    fn cases() -> serde_json::Value {
        serde_json::from_str(CASES).expect("JSON")
    }

    fn texts(value: &serde_json::Value) -> Vec<&str> {
        let texts: Vec<&str> = value
            .as_array()
            .expect("a list")
            .iter()
            .map(|text| text.as_str().expect("a text"))
            .collect();
        assert!(!texts.is_empty());
        texts
    }

    const ENDS: [(&str, TaskEnd); 3] = [
        ("done", TaskEnd::Done),
        ("failed", TaskEnd::Failed),
        ("unknown", TaskEnd::Unknown),
    ];

    #[test]
    fn reads_how_a_command_left_as_the_desktop_does() {
        let cases = cases();
        for (word, end) in ENDS {
            for answer in texts(&cases["answers"][word]) {
                assert_eq!(how_it_left(answer, TaskEnd::Stopped), end, "{answer}");
            }
        }
        // Left with 1, it is the command that says what that means.
        for end in ENDS.map(|(_, end)| end) {
            assert_eq!(how_it_left("exit code 1 · 0.02 s", end), end);
        }
    }

    #[test]
    fn tells_whose_the_exit_code_1_is_as_the_desktop_does() {
        let cases = cases();
        for (word, end) in ENDS {
            for command in texts(&cases["leftWith1"][word]) {
                assert_eq!(left_with_one(command), end, "{command}");
            }
        }
    }

    #[test]
    fn reads_a_line_however_it_is_broken_off() {
        for line in [
            "", " ", "'", "\"", "\\", "$(", ")", "((", "a && ", "| b", "é'é", "#", "git -C",
        ] {
            assert_eq!(left_with_one(line), TaskEnd::Failed, "{line}");
        }
    }

    #[test]
    fn names_the_tool_of_a_servers_task_from_the_clis_line_only() {
        let named = ended_server_tool("MCP task k1 (host/run) completed.");
        assert_eq!(named, Some(HOST_RUN));
        assert_eq!(ended_server_tool("MCP task k1 completed."), None);
        assert_eq!(ended_server_tool("Agent \"x\" (host/run) completed"), None);
    }
}
