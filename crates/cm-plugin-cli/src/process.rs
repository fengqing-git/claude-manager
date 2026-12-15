//! Runs the tools a plugin is built with (cargo, rustc, node, npm), each found once on `PATH`
//! and started with an environment of its own: only what finding programs, temporary folders and
//! proxies need comes from ours, so settings in the environment cannot change a build.
//!
//! Whoever embeds this crate can start the processes its own way ([`Spawn`]), for example to
//! keep its own handles from leaking into them. With `--progress`, what a tool's output would show
//! goes out as events instead ([`Progress`]).

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::thread;

use crate::progress::{Compiler, Lines, Parser, Progress, Sources};

/// Starts a prepared command.
pub type Spawn = dyn Fn(&mut Command) -> io::Result<Child> + Send + Sync;

/// What the environment may pass on to a tool: how to find programs and the system, where
/// temporary files go, and how to reach the network.
const PASSED: [&str; 39] = [
    "PATH",
    "HOME",
    "TMPDIR",
    "TEMP",
    "TMP",
    "RUSTUP_HOME",
    "SDKROOT",
    "DEVELOPER_DIR",
    "MACOSX_DEPLOYMENT_TARGET",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "SystemRoot",
    "SYSTEMROOT",
    "windir",
    "SystemDrive",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "PATHEXT",
    "COMSPEC",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
];

/// How a tool's output reaches the person running cm-plugin while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Echo {
    /// Kept for the report only.
    Quiet,
    /// Standard error is shown as it comes; standard output is kept (cargo's JSON).
    Errors,
    /// Both are shown as they come (to standard error).
    All,
}

#[derive(Clone)]
pub struct Runner {
    spawn: Arc<Spawn>,
    /// Whether output may be shown at all: not with `--json`, whose standard output is the report.
    pub show: bool,
    /// When on, what [`Echo`] shows goes there instead, line by line, with or without `--json`.
    pub progress: Progress,
}

impl Default for Runner {
    fn default() -> Self {
        Self::with_spawn(Arc::new(|command: &mut Command| command.spawn()))
    }
}

impl std::fmt::Debug for Runner {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Runner")
            .field("show", &self.show)
            .field("progress", &self.progress)
            .finish()
    }
}

/// One run of a tool.
#[derive(Debug)]
pub struct Run<'a> {
    pub program: &'a Path,
    pub args: Vec<OsString>,
    pub cwd: &'a Path,
    pub env: BTreeMap<String, OsString>,
    pub echo: Echo,
    /// Reads the problems a compiler reports in what it shows, for `--progress`.
    pub diagnostics: Option<Parser>,
}

impl<'a> Run<'a> {
    pub fn new(program: &'a Path, cwd: &'a Path) -> Self {
        Self {
            program,
            args: Vec::new(),
            cwd,
            env: BTreeMap::new(),
            echo: Echo::Quiet,
            diagnostics: None,
        }
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub fn args<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(mut self, args: I) -> Self {
        self.args
            .extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
        self
    }

    pub fn env(mut self, key: &str, value: impl AsRef<OsStr>) -> Self {
        self.env.insert(key.to_owned(), value.as_ref().to_owned());
        self
    }

    pub fn echo(mut self, echo: Echo) -> Self {
        self.echo = echo;
        self
    }

    /// The tool is `compiler`, running in the staged copy that `sources` describes.
    pub fn diagnostics(mut self, compiler: Compiler, sources: &Arc<Sources>) -> Self {
        self.diagnostics = Some(Parser::new(compiler, Arc::clone(sources)));
        self
    }

    /// How the run reads in a report, without the folders it ran in.
    pub fn describe(&self) -> String {
        let name = self
            .program
            .file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        let mut words = vec![name];
        words.extend(
            self.args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned()),
        );
        words.join(" ")
    }
}

#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    pub fn success(&self) -> bool {
        self.status.success()
    }

    /// The last `lines` lines of what the tool wrote, standard output first.
    pub fn tail(&self, lines: usize) -> String {
        let stdout = String::from_utf8_lossy(&self.stdout);
        let stderr = String::from_utf8_lossy(&self.stderr);
        let all: Vec<&str> = stdout.lines().chain(stderr.lines()).collect();
        all[all.len().saturating_sub(lines)..].join("\n")
    }
}

impl Runner {
    pub fn with_spawn(spawn: Arc<Spawn>) -> Self {
        Self {
            spawn,
            show: false,
            progress: Progress::default(),
        }
    }

    pub fn run(&self, run: &Run<'_>) -> io::Result<Output> {
        let mut command = Command::new(run.program);
        command
            .args(&run.args)
            .current_dir(run.cwd)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for key in PASSED {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
        command.envs(&run.env);
        let mut child = (self.spawn)(&mut command)?;
        let shown = |stream_is_shown: bool| Shown {
            echo: stream_is_shown && self.show && !self.progress.is_on(),
            lines: if stream_is_shown {
                self.progress.lines(run.diagnostics.clone())
            } else {
                None
            },
        };
        let stdout = child.stdout.take().map(|out| {
            let shown = shown(run.echo == Echo::All);
            thread::spawn(move || collect(out, shown))
        });
        let stderr = child.stderr.take().map(|err| {
            let shown = shown(run.echo != Echo::Quiet);
            thread::spawn(move || collect(err, shown))
        });
        let status = child.wait()?;
        let join =
            |reader: Option<thread::JoinHandle<io::Result<Vec<u8>>>>| -> io::Result<Vec<u8>> {
                match reader {
                    Some(handle) => handle
                        .join()
                        .map_err(|_| io::Error::other("an output reader stopped"))?,
                    None => Ok(Vec::new()),
                }
            };
        Ok(Output {
            status,
            stdout: join(stdout)?,
            stderr: join(stderr)?,
        })
    }
}

/// What becomes of the lines a tool writes on one of its streams, besides the report's copy.
struct Shown {
    /// Shown on our standard error as they come.
    echo: bool,
    /// Sent as progress events.
    lines: Option<Lines>,
}

/// Reads a pipe to its end, showing each line as `shown` says.
fn collect(pipe: impl Read, mut shown: Shown) -> io::Result<Vec<u8>> {
    let mut reader = BufReader::new(pipe);
    let mut all = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            return Ok(all);
        }
        if shown.echo {
            let mut err = io::stderr().lock();
            let _ = err.write_all(&line);
            let _ = err.flush();
        }
        if let Some(lines) = &mut shown.lines {
            lines.take(&line);
        }
        all.extend_from_slice(&line);
    }
}

/// The program `name` on `PATH`, as the system would start it.
pub fn find(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    let extensions: Vec<String> = if cfg!(windows) {
        env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned())
            .split(';')
            .filter(|extension| !extension.is_empty())
            .map(str::to_ascii_lowercase)
            .collect()
    } else {
        vec![String::new()]
    };
    env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| {
            extensions
                .iter()
                .map(move |extension| dir.join(format!("{name}{extension}")))
        })
        .find(|candidate| is_program(candidate))
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    path.is_file()
}

/// A folder to run tools in that no settings file sits above: the root of the file system that
/// holds `near`. Cargo reads `.cargo/config.toml` in every folder above the one it runs in.
pub fn neutral_dir(near: &Path) -> PathBuf {
    near.ancestors()
        .last()
        .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_on_the_path() {
        let name = if cfg!(windows) { "cmd" } else { "sh" };
        let found = find(name).expect("a shell");
        assert!(found.is_absolute());
        assert!(find("cm-plugin-no-such-program").is_none());
    }

    #[test]
    fn the_neutral_folder_is_a_root() {
        let dir = tempfile::tempdir().expect("dir");
        let root = neutral_dir(dir.path());
        assert!(root.parent().is_none(), "{root:?}");
    }

    #[cfg(unix)]
    #[test]
    fn tools_get_their_own_environment() {
        let sh = find("sh").expect("sh");
        let dir = tempfile::tempdir().expect("dir");
        // cargo sets CARGO_PKG_NAME for the tests it runs; a tool must not see it.
        assert!(env::var_os("CARGO_PKG_NAME").is_some());
        let run = Run::new(&sh, dir.path())
            .args([
                "-c",
                "printf '%s|%s' \"$CARGO_PKG_NAME\" \"$OURS\"; echo oops >&2; exit 3",
            ])
            .env("OURS", "yes");
        let output = Runner::default().run(&run).expect("run");
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "|yes");
        assert_eq!(output.tail(5), "|yes\noops");
        assert!(run.describe().starts_with("sh -c printf"));
    }

    #[cfg(unix)]
    #[test]
    fn with_progress_what_would_show_goes_out_as_events() {
        use std::path::PathBuf;

        use crate::progress::{self, Step};
        use crate::report::Report;
        use crate::stage::{Content, Staged};

        let sh = find("sh").expect("sh");
        let dir = tempfile::tempdir().expect("dir");
        let (progress, written) = progress::captured();
        let runner = Runner {
            show: true,
            progress: progress.clone(),
            ..Runner::default()
        };
        let mut staged = Staged::default();
        staged.files.insert(
            "src/lib.rs".to_owned(),
            Content::Disk(PathBuf::from("/p/src/lib.rs")),
        );
        let sources = Arc::new(Sources::new(&staged, dir.path(), &[]));
        let script = "echo kept; printf 'error: wrong\\n --> src/lib.rs:3:7\\n\\001\\n' >&2";
        let quiet = Run::new(&sh, dir.path()).args(["-c", "echo nothing >&2"]);
        let errors = Run::new(&sh, dir.path())
            .args(["-c", script])
            .echo(Echo::Errors)
            .diagnostics(Compiler::Rust, &sources);
        let report = Report::new("build", dir.path().to_path_buf());

        runner.run(&errors).expect("before any step");
        let started = progress.start(Step::Build);
        runner.run(&quiet).expect("quiet");
        let output = runner.run(&errors).expect("errors");
        progress.end(started, true, &report);

        assert_eq!(String::from_utf8_lossy(&output.stdout), "kept\n");
        let events = progress::events(&written);
        assert_eq!(events.len(), 6, "{events:#?}");
        assert_eq!(
            events[0],
            r#"{"progress":1,"step":"build","event":"start"}"#
        );
        let middle: Vec<&str> = events[1..events.len() - 1]
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(
            middle,
            [
                r#"{"progress":1,"step":"build","event":"line","text":"error: wrong"}"#,
                r#"{"progress":1,"step":"build","event":"line","text":" --> src/lib.rs:3:7"}"#,
                r#"{"progress":1,"step":"build","event":"diagnostic","severity":"error","message":"wrong","file":"src/lib.rs","line":3,"column":7}"#,
                r#"{"progress":1,"step":"build","event":"line","text":""}"#,
            ]
        );
    }
}
