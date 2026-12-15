//! The problems a compiler reports as people read them, found line by line in what it writes:
//! what is wrong and in which file, line and column.

use std::sync::Arc;

use serde::Serialize;

use super::Sources;
use crate::report::Severity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compiler {
    /// rustc, as cargo renders its diagnostics: `error[E0308]: mismatched types`, then the place
    /// on the next line, ` --> src/lib.rs:12:5`.
    Rust,
    /// tsc with `--pretty false`: `src/main.ts(12,5): error TS2322: Type …`.
    TypeScript,
}

/// A problem a compiler found at a place it named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    /// Where, when the file is the plugin's or the SDK's.
    pub place: Option<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    /// By its path in the plugin's folder (`/` between names), or the SDK's file.
    pub file: String,
    pub line: u32,
    pub column: u32,
}

/// Reads one stream of a compiler.
#[derive(Debug, Clone)]
pub struct Parser {
    compiler: Compiler,
    sources: Arc<Sources>,
    /// rustc: a problem whose place comes on a later line.
    pending: Option<(Severity, String)>,
}

impl Parser {
    pub fn new(compiler: Compiler, sources: Arc<Sources>) -> Self {
        Self {
            compiler,
            sources,
            pending: None,
        }
    }

    /// The problem `line` completes, if any. Only problems the compiler names a place for count.
    pub fn feed(&mut self, line: &str) -> Option<Diagnostic> {
        match self.compiler {
            Compiler::Rust => self.rust(line),
            Compiler::TypeScript => self.typescript(line),
        }
    }

    fn rust(&mut self, line: &str) -> Option<Diagnostic> {
        if let Some((severity, message)) = rust_header(line) {
            self.pending = Some((severity, message.to_owned()));
            return None;
        }
        let indented = line.trim_start();
        if let Some(place) = indented.strip_prefix("--> ") {
            let (severity, message) = self.pending.take()?;
            return Some(Diagnostic {
                severity,
                message,
                place: self.rust_place(place),
            });
        }
        // The place follows the problem right away; only a message of several lines, indented,
        // comes in between. A note or help of its own, or a blank line, means it named none.
        if indented.is_empty() || indented.len() == line.len() {
            self.pending = None;
        }
        None
    }

    /// `src/lib.rs:12:5`.
    fn rust_place(&self, written: &str) -> Option<Place> {
        let mut parts = written.trim().rsplitn(3, ':');
        let column = parts.next()?.parse().ok()?;
        let line = parts.next()?.parse().ok()?;
        self.place(parts.next()?, line, column)
    }

    fn typescript(&self, line: &str) -> Option<Diagnostic> {
        let (file, row, column, severity, message) = typescript_line(line)?;
        Some(Diagnostic {
            severity,
            message: message.to_owned(),
            place: self.place(file, row, column),
        })
    }

    fn place(&self, written: &str, line: u32, column: u32) -> Option<Place> {
        Some(Place {
            file: self.sources.locate(written)?,
            line,
            column,
        })
    }
}

/// A line that starts one of rustc's problems: `error[E0308]: mismatched types`.
fn rust_header(line: &str) -> Option<(Severity, &str)> {
    let (severity, rest) = match line.strip_prefix("error") {
        Some(rest) => (Severity::Error, rest),
        None => (Severity::Warning, line.strip_prefix("warning")?),
    };
    let rest = match rest.strip_prefix('[') {
        Some(code) => code.split_once(']')?.1,
        None => rest,
    };
    Some((severity, rest.strip_prefix(": ")?))
}

/// A line of tsc: `src/main.ts(12,5): error TS2322: Type …`, as its file, line, column,
/// severity and message.
fn typescript_line(line: &str) -> Option<(&str, u32, u32, Severity, &str)> {
    line.match_indices("): ").find_map(|(index, _)| {
        let (severity, message) = typescript_problem(&line[index + 3..])?;
        let head = &line[..index];
        let open = head.rfind('(')?;
        let (row, column) = head[open + 1..].split_once(',')?;
        let file = &head[..open];
        if file.is_empty() {
            return None;
        }
        Some((
            file,
            row.parse().ok()?,
            column.parse().ok()?,
            severity,
            message,
        ))
    })
}

/// `error TS2322: Type …`.
fn typescript_problem(text: &str) -> Option<(Severity, &str)> {
    let (severity, rest) = match text.strip_prefix("error ") {
        Some(rest) => (Severity::Error, rest),
        None => (Severity::Warning, text.strip_prefix("warning ")?),
    };
    let (code, message) = rest.strip_prefix("TS")?.split_once(": ")?;
    let is_code = !code.is_empty() && code.bytes().all(|byte| byte.is_ascii_digit());
    is_code.then_some((severity, message))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::stage::{Content, Staged};

    fn sources() -> Arc<Sources> {
        let mut staged = Staged::default();
        for path in ["src/lib.rs", "src/main.ts", "src/(odd)/x.ts"] {
            staged.files.insert(
                path.to_owned(),
                Content::Disk(PathBuf::from("/p").join(path)),
            );
        }
        Arc::new(Sources::new(&staged, Path::new("/t/stage"), &[]))
    }

    fn all(compiler: Compiler, text: &str) -> Vec<Diagnostic> {
        let mut parser = Parser::new(compiler, sources());
        text.lines().filter_map(|line| parser.feed(line)).collect()
    }

    fn at(file: &str, line: u32, column: u32) -> Option<Place> {
        Some(Place {
            file: file.to_owned(),
            line,
            column,
        })
    }

    fn found(severity: Severity, message: &str, place: Option<Place>) -> Diagnostic {
        Diagnostic {
            severity,
            message: message.to_owned(),
            place,
        }
    }

    #[test]
    fn rustc_problems_take_the_place_below_them() {
        let text = "   Compiling quota-alerts v1.0.0 (/t/stage)
error[E0308]: mismatched types
   --> src/lib.rs:120:5
    |
120 |     \"text\"
    |     ^^^^^^ expected `u32`, found `&str`

warning: unused variable: `count`
 --> src/lib.rs:2:9
  |
2 |     let count = 1;
  |         ^^^^^ help: if this is intentional, prefix it with an underscore: `_count`
  |
  = note: `#[warn(unused_variables)]` on by default
note: the lint level is defined here
 --> src/lib.rs:1:9
error: a problem in a dependency
 --> /cm-plugin/registry/serde-1.0.228/src/lib.rs:1:1
error: aborting due to 2 previous errors

Some errors have detailed explanations: E0308.
error: could not compile `quota-alerts` (lib) due to 2 previous errors
";
        assert_eq!(
            all(Compiler::Rust, text),
            [
                found(
                    Severity::Error,
                    "mismatched types",
                    at("src/lib.rs", 120, 5)
                ),
                found(
                    Severity::Warning,
                    "unused variable: `count`",
                    at("src/lib.rs", 2, 9)
                ),
                found(Severity::Error, "a problem in a dependency", None),
            ]
        );
    }

    #[test]
    fn rustc_problems_without_a_place_are_left_out() {
        let text = "warning: unused manifest key: package.x
   Compiling x v0.1.0
error: linking failed
  |
  = note: something
note: a note of its own
 --> src/lib.rs:1:1
error: the next one
 --> src/lib.rs:4:2
";
        assert_eq!(
            all(Compiler::Rust, text),
            [found(
                Severity::Error,
                "the next one",
                at("src/lib.rs", 4, 2)
            )]
        );
    }

    #[test]
    fn rustc_places_on_windows_and_unreadable_ones() {
        let text = "error: a
 --> src\\lib.rs:7:1
error: b
 --> C:\\Users\\x\\lib.rs:7:1
error: c
 --> <anon>
warning[E0170]: d
 --> src/lib.rs:x:1
";
        assert_eq!(
            all(Compiler::Rust, text),
            [
                found(Severity::Error, "a", at("src/lib.rs", 7, 1)),
                found(Severity::Error, "b", None),
                found(Severity::Error, "c", None),
                found(Severity::Warning, "d", None),
            ]
        );
    }

    #[test]
    fn rustc_headers() {
        assert_eq!(
            rust_header("error[E0425]: cannot find value `x`"),
            Some((Severity::Error, "cannot find value `x`"))
        );
        assert_eq!(rust_header("warning: "), Some((Severity::Warning, "")));
        for line in ["errors: x", " error: x", "note: x", "help: x", "error[E1 x"] {
            assert_eq!(rust_header(line), None, "{line}");
        }
    }

    #[test]
    fn tsc_problems_are_one_line_each() {
        let text =
            "src/main.ts(12,5): error TS2322: Type 'string' is not assignable to type 'number'.
  The expected type comes from property 'a'.
src/(odd)/x.ts(3,14): warning TS6133: 'y' is declared but its value is never read.
node_modules/x/index.d.ts(1,1): error TS1005: ';' expected.
error TS5058: The specified path does not exist: 'tsconfig.json'.
src/main.ts(1,1): error TSx: not a code
(1,1): error TS1: no file
";
        assert_eq!(
            all(Compiler::TypeScript, text),
            [
                found(
                    Severity::Error,
                    "Type 'string' is not assignable to type 'number'.",
                    at("src/main.ts", 12, 5)
                ),
                found(
                    Severity::Warning,
                    "'y' is declared but its value is never read.",
                    at("src/(odd)/x.ts", 3, 14)
                ),
                found(Severity::Error, "';' expected.", None),
            ]
        );
    }
}
