//! Checking an agent: its program is there, its version answers, and the agents that can
//! tell are signed in; and finding the agents the user's `PATH` has, the catalog's CLIs
//! among them. Nothing printed is logged.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{DetectedHostAgent, HostAgentKind};

use super::catalog::{self, Cli};
use super::computer::{Computer, Ran};
use super::{Agent, Problem, program};
use crate::team::stream;

const CHECK_LIMIT: Duration = Duration::from_secs(10);
const MAX_VERSION_CHARS: usize = 100;
const MAX_REASON_CHARS: usize = 160;
const VERSION: &[&str] = &["--version"];

/// What one check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Checked {
    pub(crate) version: Option<String>,
    pub(crate) problem: Option<Problem>,
}

/// An agent program to look for on `PATH`.
struct Wanted {
    kind: HostAgentKind,
    cli: Option<&'static Cli>,
    names: &'static [&'static str],
}

impl Computer {
    /// A custom program is never run to check it: it might start working on an empty task.
    pub(crate) async fn check_agent(&self, agent: &Agent) -> Checked {
        let program = agent.program.clone();
        let missing = tokio::task::spawn_blocking(move || program::problem(&program))
            .await
            .unwrap_or(Some(Problem::NotFound));
        if let Some(problem) = missing {
            return Checked {
                version: agent.version.clone(),
                problem: Some(problem),
            };
        }
        if agent.kind == HostAgentKind::Custom {
            return Checked {
                version: None,
                problem: None,
            };
        }
        let version = match self.version(&agent.program, agent.cli).await {
            Ok(version) => version,
            Err(reason) => {
                return Checked {
                    version: agent.version.clone(),
                    problem: Some(Problem::VersionFailed(reason)),
                };
            }
        };
        let problem = match self.is_signed_in(agent).await {
            Some(false) => Some(Problem::SignedOut),
            Some(true) | None => None,
        };
        Checked {
            version: Some(version),
            problem,
        }
    }

    async fn version(&self, program: &Path, cli: Option<&Cli>) -> Result<String, String> {
        let args = cli.map_or(VERSION, |cli| cli.version);
        let ran = self.check(program, args, CHECK_LIMIT).await?;
        version_of(&ran)
    }

    /// `cli` as the version of it that `program` is takes things; asks the program only when
    /// there are versions that differ.
    pub(crate) async fn as_installed(&self, cli: &'static Cli, program: &Path) -> &'static Cli {
        if cli.older.is_empty() {
            return cli;
        }
        match self.version(program, Some(cli)).await {
            Ok(version) => cli.as_of(&version),
            Err(_) => {
                tracing::warn!(
                    cli = cli.id,
                    "did not say its version; taken for the newest"
                );
                cli
            }
        }
    }

    /// `None` when it cannot be told.
    async fn is_signed_in(&self, agent: &Agent) -> Option<bool> {
        match agent.kind {
            HostAgentKind::Codex => {
                let env = self.environment_of(agent.codex_home.as_deref()).await;
                let ran = self
                    .check_in(env, &agent.program, &["login", "status"], CHECK_LIMIT)
                    .await
                    .ok()?;
                Some(ran.code == Some(0))
            }
            HostAgentKind::ClaudeCode => {
                let ran = self
                    .check(&agent.program, &["auth", "status", "--json"], CHECK_LIMIT)
                    .await
                    .ok()?;
                is_logged_in(&ran.stdout)
            }
            // None of the catalog's CLIs has a documented sign-in check; a run that is signed
            // out fails with the CLI's own words (`cause::of_agent`).
            HostAgentKind::Gemini
            | HostAgentKind::Antigravity
            | HostAgentKind::Custom
            | HostAgentKind::Cli => None,
        }
    }

    /// Codex, Claude Code, Gemini CLI, Antigravity CLI and the catalog's CLIs on the login
    /// shell's `PATH`, with their versions. A CLI whose name other tools share is listed only
    /// when it says it is that CLI.
    pub(crate) async fn detect(&self) -> Vec<DetectedHostAgent> {
        let environment = self.environment().await;
        let get = |name: &str| {
            environment
                .iter()
                .find(|(key, _)| {
                    if cfg!(windows) {
                        key.eq_ignore_ascii_case(name)
                    } else {
                        key == name
                    }
                })
                .map(|(_, value)| value.clone())
        };
        let (path, extensions) = (get("PATH"), get("PATHEXT"));
        let found = tokio::task::spawn_blocking(move || {
            wanted()
                .into_iter()
                .filter_map(|wanted| {
                    let found = wanted.names.iter().find_map(|name| {
                        program::find(name, path.as_deref(), extensions.as_deref())
                    })?;
                    (!is_claude_manager(&found)).then_some((wanted, found))
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let identified = futures::future::join_all(
            found
                .into_iter()
                .map(|(wanted, path)| async move { self.identify(wanted, path).await }),
        )
        .await;
        identified.into_iter().flatten().collect()
    }

    /// The program as found, with its version; `None` when it is another tool of that name.
    async fn identify(&self, wanted: Wanted, path: PathBuf) -> Option<DetectedHostAgent> {
        let version = self.version(&path, wanted.cli).await;
        if let Some(marker) = wanted.cli.and_then(|cli| cli.marker.as_ref()) {
            let printed = if marker.args == wanted.cli?.version {
                version.clone().unwrap_or_default()
            } else {
                let ran = self.check(&path, marker.args, CHECK_LIMIT).await.ok()?;
                format!("{}\n{}", ran.stdout, ran.stderr)
            };
            if !wanted.cli?.is_marked(&printed) {
                return None;
            }
        }
        Some(DetectedHostAgent {
            kind: wanted.kind,
            cli: wanted.cli.map(Cli::view),
            program: path.display().to_string(),
            version: version.ok(),
        })
    }
}

/// The agents Claude Manager has adapters for, then the catalog's CLIs.
fn wanted() -> Vec<Wanted> {
    fn adapter(kind: HostAgentKind, names: &'static [&'static str]) -> Wanted {
        Wanted {
            kind,
            cli: None,
            names,
        }
    }
    let mut wanted = vec![
        adapter(HostAgentKind::Codex, &["codex"]),
        adapter(HostAgentKind::ClaudeCode, &["claude"]),
        adapter(HostAgentKind::Gemini, &["gemini"]),
        adapter(HostAgentKind::Antigravity, &["agy"]),
    ];
    wanted.extend(catalog::CLIS.iter().map(|cli| Wanted {
        kind: HostAgentKind::Cli,
        cli: Some(cli),
        names: cli.programs,
    }));
    wanted
}

/// The first line it printed, short; an error unless it exited 0.
fn version_of(ran: &Ran) -> Result<String, String> {
    let first = |text: &str| {
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(|line| stream::clean(line, MAX_VERSION_CHARS))
    };
    match ran.code {
        Some(0) => first(&ran.stdout)
            .or_else(|| first(&ran.stderr))
            .ok_or_else(|| "it printed nothing".to_owned()),
        code => {
            let said = first(&ran.stderr)
                .or_else(|| first(&ran.stdout))
                .map(|line| stream::clean(&line, MAX_REASON_CHARS));
            let code =
                code.map_or_else(|| "a signal".to_owned(), |code| format!("exit code {code}"));
            Err(match said {
                Some(said) => format!("{code}: {said}"),
                None => code,
            })
        }
    }
}

/// `claude auth status --json`: only `loggedIn` is read; the rest names the account.
fn is_logged_in(stdout: &str) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    value.get("loggedIn")?.as_bool()
}

/// A `claude` on `PATH` that is Claude Manager's own `cm` (its `claudeN` links) is not an
/// agent.
fn is_claude_manager(path: &Path) -> bool {
    std::fs::canonicalize(path).is_ok_and(|real| {
        real.file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case("cm"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran(code: Option<i32>, stdout: &str, stderr: &str) -> Ran {
        Ran {
            code,
            stdout: stdout.into(),
            stderr: stderr.into(),
        }
    }

    #[test]
    fn versions_are_the_first_line_printed() {
        assert_eq!(
            version_of(&ran(Some(0), "codex-cli 0.163.0\n", "")).unwrap(),
            "codex-cli 0.163.0"
        );
        assert_eq!(
            version_of(&ran(Some(0), "\n  2.1.323 (Claude Code)\nmore", "")).unwrap(),
            "2.1.323 (Claude Code)"
        );
        assert_eq!(version_of(&ran(Some(0), "", "0.9.0\n")).unwrap(), "0.9.0");
        assert!(version_of(&ran(Some(0), " \n", "")).is_err());
        assert_eq!(
            version_of(&ran(Some(2), "", "error: unknown flag\n")).unwrap_err(),
            "exit code 2: error: unknown flag"
        );
        assert_eq!(version_of(&ran(None, "", "")).unwrap_err(), "a signal");
        let long = version_of(&ran(Some(0), &format!("\u{1b}[1m{}", "v".repeat(500)), "")).unwrap();
        assert!(long.chars().count() <= MAX_VERSION_CHARS);
        assert!(!long.contains('\u{1b}'));
    }

    #[test]
    fn sign_in_is_read_from_one_field_only() {
        assert_eq!(
            is_logged_in(r#"{"loggedIn": true, "email": "x@example.com"}"#),
            Some(true)
        );
        assert_eq!(is_logged_in(r#"{"loggedIn": false}"#), Some(false));
        assert_eq!(is_logged_in("Not logged in"), None);
        assert_eq!(is_logged_in(r#"{"loggedIn": "yes"}"#), None);
    }

    #[test]
    fn the_adapters_come_first_then_every_catalog_cli() {
        let wanted = wanted();
        let kinds: Vec<HostAgentKind> = wanted.iter().take(4).map(|wanted| wanted.kind).collect();
        assert_eq!(
            kinds,
            [
                HostAgentKind::Codex,
                HostAgentKind::ClaudeCode,
                HostAgentKind::Gemini,
                HostAgentKind::Antigravity
            ]
        );
        assert_eq!(wanted.len(), 4 + catalog::CLIS.len());
        assert!(
            wanted[4..]
                .iter()
                .all(|wanted| wanted.kind == HostAgentKind::Cli && wanted.cli.is_some())
        );
    }

    #[cfg(unix)]
    #[test]
    fn claude_managers_own_links_are_not_agents() {
        let dir = tempfile::tempdir().unwrap();
        let cm = dir.path().join("cm");
        std::fs::write(&cm, "").unwrap();
        let link = dir.path().join("claude");
        std::os::unix::fs::symlink(&cm, &link).unwrap();
        assert!(is_claude_manager(&link));
        let real = dir.path().join("claude-real");
        std::fs::write(&real, "").unwrap();
        assert!(!is_claude_manager(&real));
    }
}
