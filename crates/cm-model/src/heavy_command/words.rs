//! A command line split into simple commands and their words, the way a shell would read
//! it closely enough to find the programs it starts. Not a shell parser: expansions stay as
//! written, and anything it cannot read (an unclosed quote) gives up.

use super::Syntax;

/// The simple commands of `line`, each as its words; `None` when a quote is never closed.
pub(super) fn commands(line: &str, syntax: Syntax) -> Option<Vec<Vec<String>>> {
    let text = match syntax {
        Syntax::Posix => without_here_documents(&line.replace("\\\n", " ")),
        Syntax::PowerShell => line.to_owned(),
    };
    let mut lexer = Lexer {
        commands: Vec::new(),
        words: Vec::new(),
        word: None,
        is_redirect_target: false,
    };
    let mut chars = text.chars().peekable();
    while let Some(next) = chars.next() {
        match next {
            ' ' | '\t' | '\r' => lexer.end_word(),
            // `&>file`: a redirect, not a separator.
            '&' if chars.peek() == Some(&'>') => {}
            '\n' | ';' | '&' | '|' | '(' | ')' => lexer.end_command(),
            '<' | '>' => {
                // `2>`: the descriptor before the arrow is not a word of the command.
                if lexer.word.as_deref().is_some_and(is_descriptor) {
                    lexer.word = None;
                } else {
                    lexer.end_word();
                }
                while chars
                    .next_if(|next| matches!(next, '<' | '>' | '&'))
                    .is_some()
                {}
                lexer.is_redirect_target = true;
            }
            '#' if lexer.word.is_none() => {
                while chars.peek().is_some_and(|next| *next != '\n') {
                    chars.next();
                }
            }
            '\'' => {
                let word = lexer.word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        other => word.push(other),
                    }
                }
            }
            '"' => {
                let word = lexer.word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' if syntax == Syntax::Posix => match chars.next()? {
                            escaped @ ('"' | '\\' | '$' | '`') => word.push(escaped),
                            other => {
                                word.push('\\');
                                word.push(other);
                            }
                        },
                        other => word.push(other),
                    }
                }
            }
            '\\' if syntax == Syntax::Posix => {
                if let Some(escaped) = chars.next() {
                    lexer.word.get_or_insert_default().push(escaped);
                }
            }
            other => lexer.word.get_or_insert_default().push(other),
        }
    }
    lexer.end_command();
    Some(lexer.commands)
}

struct Lexer {
    commands: Vec<Vec<String>>,
    words: Vec<String>,
    word: Option<String>,
    /// The next word names a file to redirect to or from, not an argument.
    is_redirect_target: bool,
}

impl Lexer {
    fn end_word(&mut self) {
        let Some(word) = self.word.take() else {
            return;
        };
        if self.is_redirect_target {
            self.is_redirect_target = false;
            return;
        }
        self.words.push(word);
    }

    fn end_command(&mut self) {
        self.end_word();
        self.is_redirect_target = false;
        if !self.words.is_empty() {
            self.commands.push(std::mem::take(&mut self.words));
        }
    }
}

fn is_descriptor(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit())
}

/// `line` without the bodies of its here-documents, which are text, not commands.
fn without_here_documents(line: &str) -> String {
    let mut kept = String::with_capacity(line.len());
    let mut pending: Vec<(String, bool)> = Vec::new();
    for text in line.split('\n') {
        if let Some((delimiter, strips_tabs)) = pending.first() {
            let candidate = if *strips_tabs {
                text.trim_start_matches('\t')
            } else {
                text
            };
            if candidate == delimiter {
                pending.remove(0);
            }
            continue;
        }
        pending.extend(here_document_delimiters(text));
        kept.push_str(text);
        kept.push('\n');
    }
    kept
}

/// The delimiters of the here-documents that start on `text`, in order, with whether the
/// body may indent them with tabs (`<<-`).
fn here_document_delimiters(text: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("<<") {
        rest = &rest[at + 2..];
        if rest.starts_with('<') {
            // `<<<` is a here-string: no body follows.
            rest = &rest[1..];
            continue;
        }
        let strips_tabs = rest.starts_with('-');
        if strips_tabs {
            rest = &rest[1..];
        }
        let trimmed = rest.trim_start_matches([' ', '\t']);
        let (quote, unquoted) = match trimmed.chars().next() {
            Some(quote @ ('\'' | '"')) => (Some(quote), &trimmed[1..]),
            _ => (None, trimmed),
        };
        let length = unquoted
            .find(|next: char| !(next.is_ascii_alphanumeric() || next == '_'))
            .unwrap_or(unquoted.len());
        if length == 0 {
            continue;
        }
        let delimiter = &unquoted[..length];
        let after = &unquoted[length..];
        rest = match quote {
            Some(quote) => after.strip_prefix(quote).unwrap_or(after),
            None => after,
        };
        found.push((delimiter.to_owned(), strips_tabs));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<Vec<String>> {
        commands(line, Syntax::Posix).unwrap()
    }

    #[test]
    fn splits_at_separators_and_keeps_quoted_words_whole() {
        assert_eq!(
            words("cd 'my dir' && make -j8; echo \"a b\" | tee log"),
            [
                vec!["cd", "my dir"],
                vec!["make", "-j8"],
                vec!["echo", "a b"],
                vec!["tee", "log"]
            ]
        );
    }

    #[test]
    fn leaves_out_redirect_targets_comments_and_here_document_bodies() {
        assert_eq!(
            words("cargo test > out.txt 2>&1 # all of it\ncat <<'EOF' >notes\nmake\nEOF\nls"),
            [vec!["cargo", "test"], vec!["cat"], vec!["ls"]]
        );
    }

    #[test]
    fn gives_up_on_an_unclosed_quote() {
        assert!(commands("echo 'open", Syntax::Posix).is_none());
        assert!(commands("echo \"open", Syntax::PowerShell).is_none());
    }

    #[test]
    fn powershell_keeps_backslashes_in_paths() {
        assert_eq!(
            commands(
                r#"& "C:\Tools\cargo.exe" build; npm.cmd test"#,
                Syntax::PowerShell
            )
            .unwrap(),
            [
                vec![r"C:\Tools\cargo.exe", "build"],
                vec!["npm.cmd", "test"]
            ]
        );
    }
}
