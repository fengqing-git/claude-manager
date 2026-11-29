//! What the lines `type -a` prints mean. Answers start with "<name> is "; other lines, such as
//! the function bodies bash and fish print, are skipped. Each shell words its answers its own
//! way: the bash 3.2 and zsh 5.9 that ship with macOS were checked, fish's wording was not.

use super::{ShellEntry, ShellKind};

/// macOS paths are at most 1024 bytes, so no real path is cut short.
const MAX_TEXT: usize = 1024;

/// What `type -a <name>` printed about `name`, in lookup order.
pub(super) fn entries(kind: ShellKind, name: &str, lines: &[&str]) -> Vec<ShellEntry> {
    let answer_start = format!("{name} is ");
    let mut entries = Vec::new();
    let mut lines = lines.iter().peekable();
    while let Some(line) = lines.next() {
        let Some(entry) = line
            .strip_prefix(&answer_start)
            .and_then(|answer| read_answer(kind, answer))
        else {
            continue;
        };
        let entry = match entry {
            // fish names the file on the line after the answer.
            ShellEntry::Function { file: None } if kind == ShellKind::Fish => {
                ShellEntry::Function {
                    file: lines.peek().and_then(|next| fish_function_file(next)),
                }
            }
            entry => entry,
        };
        entries.push(entry);
    }
    entries
}

/// `text` cut to at most 1024 characters.
pub(super) fn truncated(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

fn read_answer(kind: ShellKind, answer: &str) -> Option<ShellEntry> {
    match kind {
        ShellKind::Zsh => zsh_entry(answer),
        ShellKind::Bash => bash_entry(answer),
        ShellKind::Fish => fish_entry(answer),
    }
}

fn zsh_entry(answer: &str) -> Option<ShellEntry> {
    let definition = answer
        .strip_prefix("an alias for ")
        .or_else(|| answer.strip_prefix("a global alias for "));
    if let Some(definition) = definition {
        return Some(alias(definition));
    }
    if let Some(source) = answer.strip_prefix("a shell function from ") {
        return Some(ShellEntry::Function {
            file: Some(truncated(&unquoted(source))),
        });
    }
    if let Some(path) = answer.strip_prefix("hashed to ") {
        return file(path);
    }
    match answer {
        "a shell function" | "an autoload shell function" => {
            Some(ShellEntry::Function { file: None })
        }
        "a shell builtin" => Some(ShellEntry::Builtin),
        "a reserved word" => Some(ShellEntry::Keyword),
        _ => file(answer),
    }
}

fn bash_entry(answer: &str) -> Option<ShellEntry> {
    // The closing quote is missing on the first line of a definition that spans lines.
    if let Some(definition) = answer.strip_prefix("aliased to `") {
        return Some(alias(definition.strip_suffix('\'').unwrap_or(definition)));
    }
    if let Some(path) = answer.strip_prefix("hashed (") {
        return file(path.strip_suffix(')').unwrap_or(path));
    }
    match answer {
        "a function" => Some(ShellEntry::Function { file: None }),
        "a shell builtin" => Some(ShellEntry::Builtin),
        "a shell keyword" => Some(ShellEntry::Keyword),
        _ => file(answer),
    }
}

fn fish_entry(answer: &str) -> Option<ShellEntry> {
    match answer {
        "a function with definition" => Some(ShellEntry::Function { file: None }),
        "a builtin" => Some(ShellEntry::Builtin),
        _ => file(answer),
    }
}

fn alias(definition: &str) -> ShellEntry {
    ShellEntry::Alias {
        definition: truncated(definition),
    }
}

/// An absolute path; anything else, such as a path found through a relative `PATH` entry, is
/// not a file the shell reliably runs.
fn file(path: &str) -> Option<ShellEntry> {
    let path = unquoted(path);
    path.starts_with('/').then(|| ShellEntry::File {
        path: truncated(&path),
    })
}

/// Undoes zsh's quoting of a path that holds spaces or quotes, such as `'/a b/it'\''s'`. Other
/// text is returned as it is.
fn unquoted(text: &str) -> String {
    if !text.starts_with('\'') {
        return text.to_owned();
    }
    let mut plain = String::with_capacity(text.len());
    let mut is_quoted = false;
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        match character {
            '\'' => is_quoted = !is_quoted,
            '\\' if !is_quoted => plain.extend(characters.next()),
            character => plain.push(character),
        }
    }
    plain
}

/// The file in `# Defined in <file> @ line <number>`.
fn fish_function_file(line: &str) -> Option<String> {
    let place = line.strip_prefix("# Defined in ")?;
    let file = match place.rsplit_once(" @ line ") {
        Some((file, number)) if number.bytes().all(|byte| byte.is_ascii_digit()) => file,
        _ => place,
    };
    Some(truncated(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alias_of(definition: &str) -> Option<ShellEntry> {
        Some(ShellEntry::Alias {
            definition: definition.to_owned(),
        })
    }

    fn function_in(file: Option<&str>) -> Option<ShellEntry> {
        Some(ShellEntry::Function {
            file: file.map(str::to_owned),
        })
    }

    fn file_at(path: &str) -> Option<ShellEntry> {
        Some(ShellEntry::File {
            path: path.to_owned(),
        })
    }

    fn assert_reads(kind: ShellKind, cases: &[(&str, Option<ShellEntry>)]) {
        for (answer, expected) in cases {
            assert_eq!(&read_answer(kind, answer), expected, "{answer:?}");
        }
    }

    #[test]
    fn reads_zsh_answers() {
        assert_reads(
            ShellKind::Zsh,
            &[
                ("an alias for echo old tool", alias_of("echo old tool")),
                ("a global alias for | grep x", alias_of("| grep x")),
                (
                    "a shell function from /Users/a/.zshrc",
                    function_in(Some("/Users/a/.zshrc")),
                ),
                (
                    "a shell function from '/Users/a/my dir/tools.zsh'",
                    function_in(Some("/Users/a/my dir/tools.zsh")),
                ),
                ("a shell function", function_in(None)),
                ("an autoload shell function", function_in(None)),
                ("a shell builtin", Some(ShellEntry::Builtin)),
                ("a reserved word", Some(ShellEntry::Keyword)),
                ("hashed to /bin/ls", file_at("/bin/ls")),
                ("/usr/local/bin/claude", file_at("/usr/local/bin/claude")),
                (
                    r"'/Users/a/it'\''s here/claude'",
                    file_at("/Users/a/it's here/claude"),
                ),
                (r"$'/Users/a/tab\there/claude'", None),
                ("bin/claude", None),
                ("a suffix alias for cat", None),
            ],
        );
    }

    #[test]
    fn reads_bash_answers() {
        assert_reads(
            ShellKind::Bash,
            &[
                ("aliased to `echo old tool'", alias_of("echo old tool")),
                ("aliased to `echo it's'", alias_of("echo it's")),
                ("aliased to `echo first line", alias_of("echo first line")),
                ("a function", function_in(None)),
                ("a shell builtin", Some(ShellEntry::Builtin)),
                ("a shell keyword", Some(ShellEntry::Keyword)),
                ("hashed (/bin/ls)", file_at("/bin/ls")),
                (
                    "/Users/a/my tools/claude",
                    file_at("/Users/a/my tools/claude"),
                ),
                ("./claude", None),
                ("a reserved word", None),
            ],
        );
    }

    #[test]
    fn reads_fish_answers() {
        assert_reads(
            ShellKind::Fish,
            &[
                ("a function with definition", function_in(None)),
                ("a builtin", Some(ShellEntry::Builtin)),
                (
                    "/opt/homebrew/bin/claude",
                    file_at("/opt/homebrew/bin/claude"),
                ),
                ("a shell builtin", None),
                ("relative/claude", None),
            ],
        );
    }

    #[test]
    fn skips_function_bodies_and_answers_about_other_names() {
        let lines = [
            "claude is a function",
            "claude () ",
            "{ ",
            "    echo claude is here",
            "}",
            "claude-work is /usr/local/bin/claude-work",
            "claude is /usr/local/bin/claude",
        ];
        assert_eq!(
            entries(ShellKind::Bash, "claude", &lines),
            [
                ShellEntry::Function { file: None },
                ShellEntry::File {
                    path: "/usr/local/bin/claude".to_owned()
                },
            ]
        );
    }

    #[test]
    fn skips_zsh_not_found_messages() {
        assert_eq!(entries(ShellKind::Zsh, "claude", &["claude not found"]), []);
    }

    #[test]
    fn reads_where_fish_defined_a_function() {
        let lines = [
            "claude is a function with definition",
            "# Defined in /Users/a/.config/fish/config.fish @ line 3",
            "function claude",
            "    echo claude is here",
            "end",
            "claude is a function with definition",
            "# Defined via `source`",
            "claude is a function with definition",
            "# Defined in /Users/a/my @ line tools/claude.fish",
        ];
        assert_eq!(
            entries(ShellKind::Fish, "claude", &lines),
            [
                ShellEntry::Function {
                    file: Some("/Users/a/.config/fish/config.fish".to_owned())
                },
                ShellEntry::Function { file: None },
                ShellEntry::Function {
                    file: Some("/Users/a/my @ line tools/claude.fish".to_owned())
                },
            ]
        );
    }

    #[test]
    fn cuts_long_definitions_and_paths() {
        let long = "x".repeat(5000);
        let alias_line = format!("claude is an alias for {long}");
        let file_line = format!("claude is /{long}");
        let entries = entries(ShellKind::Zsh, "claude", &[&alias_line, &file_line]);
        assert_eq!(
            entries,
            [
                ShellEntry::Alias {
                    definition: "x".repeat(MAX_TEXT)
                },
                ShellEntry::File {
                    path: format!("/{}", "x".repeat(MAX_TEXT - 1))
                },
            ]
        );
    }
}
