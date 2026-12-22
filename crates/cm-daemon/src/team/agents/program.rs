//! What the user may register: a name, an absolute path to a program file (never a shell
//! command line), and for a custom agent a plain list of fixed arguments.

use std::path::{Path, PathBuf};

use cm_proto::HostAgentKind;

use super::Problem;
use super::catalog::{self, Cli};
use crate::mcp::command;

const MAX_NAME_CHARS: usize = 60;
const MAX_PROGRAM_BYTES: usize = 4096;
const MAX_ARGS: usize = 32;
const MAX_ARG_BYTES: usize = 4096;
/// One line of plain text, at most 60 characters.
pub(super) fn name(text: &str) -> Result<String, String> {
    let name = text.trim();
    if name.is_empty() {
        return Err("the agent needs a name".into());
    }
    if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(format!(
            "the name must be one line of at most {MAX_NAME_CHARS} characters"
        ));
    }
    Ok(name.to_owned())
}

/// An absolute path to a program file that exists and can run. Blocking.
pub(super) fn program(text: &str) -> Result<PathBuf, String> {
    if text.is_empty() || text.len() > MAX_PROGRAM_BYTES || text.chars().any(char::is_control) {
        return Err("the program must be the path of a program file".into());
    }
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return Err("the program must be an absolute path, not a command".into());
    }
    match problem(&path) {
        None => Ok(path),
        Some(Problem::NotFound) => Err(format!("{text} does not exist")),
        Some(_) => Err(format!(
            "{text} is not a program file this computer can run"
        )),
    }
}

/// Fixed arguments, for a custom agent only: the others get theirs from Claude Manager.
pub(super) fn args(kind: HostAgentKind, args: Vec<String>) -> Result<Vec<String>, String> {
    if kind != HostAgentKind::Custom && !args.is_empty() {
        return Err("only a custom agent takes fixed arguments".into());
    }
    if args.len() > MAX_ARGS {
        return Err(format!("at most {MAX_ARGS} arguments"));
    }
    if args
        .iter()
        .any(|arg| arg.len() > MAX_ARG_BYTES || arg.contains('\0'))
    {
        return Err("an argument is too long or contains a NUL character".into());
    }
    Ok(args)
}

/// The catalog CLI a `cli` agent is; no other kind names one.
pub(super) fn cli(kind: HostAgentKind, id: Option<&str>) -> Result<Option<&'static Cli>, String> {
    match (kind, id) {
        (HostAgentKind::Cli, Some(id)) => catalog::find(id).map(Some).ok_or_else(|| {
            format!(
                "{} is not an agent CLI Claude Manager knows; team.agentCatalog lists them",
                crate::team::stream::clean(id, 40)
            )
        }),
        (HostAgentKind::Cli, None) => Err("a cli agent needs the id of its CLI".into()),
        (_, Some(_)) => Err("only a cli agent names a CLI from the catalog".into()),
        (_, None) => Ok(None),
    }
}

/// A model name for the agent's own `--model`; a custom agent takes its model in its fixed
/// arguments instead. `cli` is the catalog CLI a `cli` agent is.
pub(super) fn model(
    kind: HostAgentKind,
    cli: Option<&Cli>,
    model: Option<String>,
) -> Result<Option<String>, String> {
    let model = model.filter(|model| !model.trim().is_empty());
    if let (Some(model), Some(cli)) = (&model, cli) {
        return cli.checked_model(model.trim()).map(Some);
    }
    match model {
        Some(_) if kind == HostAgentKind::Custom => {
            Err("a custom agent takes its model in its fixed arguments".into())
        }
        Some(_) if kind == HostAgentKind::Gemini => Err(
            "Gemini CLI does not offer a list of models, so it uses its own setting; leave the \
             model empty"
                .into(),
        ),
        Some(model) => super::super::limits::model(model.trim()).map(Some),
        None => Ok(None),
    }
}

/// A reasoning effort as entered: Gemini CLI and custom programs have none Claude Manager
/// can set. Which ones a model takes comes from the agent's own list ([`super::options`]), and
/// which words a catalog CLI takes from its entry.
pub(super) fn effort(
    kind: HostAgentKind,
    cli: Option<&Cli>,
    effort: Option<String>,
) -> Result<Option<String>, String> {
    let Some(effort) = effort
        .map(|effort| effort.trim().to_owned())
        .filter(|effort| !effort.is_empty())
    else {
        return Ok(None);
    };
    if let Some(cli) = cli {
        return cli.checked_effort(&effort).map(Some);
    }
    match kind {
        HostAgentKind::ClaudeCode | HostAgentKind::Codex | HostAgentKind::Antigravity => {
            Ok(Some(effort))
        }
        HostAgentKind::Gemini => {
            Err("Gemini CLI has no reasoning effort Claude Manager can set; leave it empty".into())
        }
        HostAgentKind::Custom | HostAgentKind::Cli => Err("a custom agent has no reasoning \
            effort Claude Manager can set; put it in its fixed arguments"
            .into()),
    }
}

/// At least one; there is no upper limit.
pub(super) fn concurrency(count: u32) -> Result<u32, String> {
    if count >= 1 {
        Ok(count)
    } else {
        Err("concurrency must be at least 1".into())
    }
}

/// Why the program cannot run now, or `None`. Blocking.
pub(crate) fn problem(path: &Path) -> Option<Problem> {
    let Ok(metadata) = std::fs::metadata(path) else {
        return Some(Problem::NotFound);
    };
    if metadata.is_file() && is_runnable(path) {
        None
    } else {
        Some(Problem::NotExecutable)
    }
}

/// Where the login shell's `PATH` finds `name`. Blocking.
pub(super) fn find(name: &str, path: Option<&str>, extensions: Option<&str>) -> Option<PathBuf> {
    if cfg!(windows) {
        command::resolve_windows(name, "", path, extensions, |candidate| {
            Path::new(candidate).is_file()
        })
        .map(PathBuf::from)
    } else {
        let _ = extensions;
        command::resolve_unix(name, Path::new("/"), path, command::is_runnable)
    }
}

/// Unix: an execute bit. Windows: an extension Windows runs.
fn is_runnable(path: &Path) -> bool {
    if cfg!(windows) {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                ["exe", "com", "cmd", "bat"]
                    .iter()
                    .any(|known| extension.eq_ignore_ascii_case(known))
            })
    } else {
        command::is_runnable(path)
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn file(dir: &Path, name: &str, mode: u32) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn programs_are_absolute_paths_to_executable_files() {
        let dir = tempfile::tempdir().unwrap();
        let runnable = file(dir.path(), "agent", 0o755);
        let plain = file(dir.path(), "notes", 0o644);
        assert_eq!(program(runnable.to_str().unwrap()).unwrap(), runnable);
        assert!(program("codex").unwrap_err().contains("absolute path"));
        assert!(
            program("codex --yolo")
                .unwrap_err()
                .contains("absolute path")
        );
        assert!(
            program(plain.to_str().unwrap())
                .unwrap_err()
                .contains("not a program")
        );
        assert!(program(dir.path().to_str().unwrap()).is_err(), "a folder");
        let missing = dir.path().join("missing");
        assert!(
            program(missing.to_str().unwrap())
                .unwrap_err()
                .contains("does not exist")
        );
        assert!(program("/bin/sh\n-c").is_err());
        assert!(program("").is_err());
        assert_eq!(problem(&missing), Some(Problem::NotFound));
        assert_eq!(problem(&plain), Some(Problem::NotExecutable));
        assert_eq!(problem(&runnable), None);
    }

    #[test]
    fn only_custom_agents_take_arguments_and_they_stay_a_plain_list() {
        let args_given = vec!["--quiet".to_owned(), "a b; rm -rf /".to_owned()];
        assert_eq!(
            args(HostAgentKind::Custom, args_given.clone()).unwrap(),
            args_given
        );
        assert!(args(HostAgentKind::Codex, args_given).is_err());
        assert!(args(HostAgentKind::Custom, vec!["a\0b".into()]).is_err());
        assert!(args(HostAgentKind::Custom, vec!["x".into(); 33]).is_err());
        assert!(model(HostAgentKind::Custom, None, Some("fast".into())).is_err());
        assert_eq!(
            model(HostAgentKind::Codex, None, Some(" gpt-5-codex ".into())).unwrap(),
            Some("gpt-5-codex".into())
        );
        assert!(model(HostAgentKind::Codex, None, Some("--yolo".into())).is_err());
        assert_eq!(
            model(HostAgentKind::Gemini, None, Some("  ".into())).unwrap(),
            None
        );
        assert!(concurrency(0).is_err());
        assert_eq!(concurrency(4).unwrap(), 4);
        assert_eq!(concurrency(250).unwrap(), 250, "no upper limit");
        assert_eq!(name("  Codex fast ").unwrap(), "Codex fast");
        assert!(name("two\nlines").is_err());
        assert!(name(&"x".repeat(61)).is_err());
    }

    #[test]
    fn only_codex_and_claude_code_take_a_model_and_an_effort() {
        use HostAgentKind::*;
        assert_eq!(
            effort(Codex, None, Some(" max ".into())).unwrap(),
            Some("max".into())
        );
        assert_eq!(
            effort(ClaudeCode, None, Some("xhigh".into())).unwrap(),
            Some("xhigh".into())
        );
        let gemini = effort(Gemini, None, Some("high".into())).unwrap_err();
        assert!(
            gemini.contains("Gemini CLI has no reasoning effort"),
            "{gemini}"
        );
        assert!(
            effort(Custom, None, Some("high".into()))
                .unwrap_err()
                .contains("custom agent")
        );
        assert!(
            model(Gemini, None, Some("gemini-2.5-pro".into()))
                .unwrap_err()
                .contains("does not offer")
        );
        for kind in [ClaudeCode, Codex, Gemini, Custom] {
            assert_eq!(effort(kind, None, None).unwrap(), None);
            assert_eq!(
                effort(kind, None, Some(" ".into())).unwrap(),
                None,
                "empty is the default"
            );
            assert_eq!(model(kind, None, None).unwrap(), None);
        }
    }

    #[test]
    fn finds_programs_on_the_login_path_only_in_absolute_folders() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let codex = file(&bin, "codex", 0o755);
        file(&bin, "gemini", 0o644);
        let path = format!("relative:{}", bin.display());
        assert_eq!(find("codex", Some(&path), None), Some(codex));
        assert_eq!(find("gemini", Some(&path), None), None, "not executable");
        assert_eq!(find("claude", Some(&path), None), None);
        assert_eq!(find("codex", None, None), None);
    }
}
