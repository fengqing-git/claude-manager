//! Claude Manager's own `host` server: `cm-hostctl`, shipped next to the daemon, which gives
//! an account's Linux control of this computer (docs/host-control.md).

use std::path::{Path, PathBuf};

use cm_proto::McpTransport;

use super::discovery::{Discovered, Scope};
use super::spec::{Secrets, Spec};

pub(crate) const ID: &str = "builtin:hostctl";
/// The name Claude Code knows it by: its tools are `mcp__host__…`.
pub(crate) const NAME: &str = "host";
/// The permission rule that lets Claude Code use every `host` tool without asking.
pub(crate) const ALLOW_RULE: &str = "mcp__host";

pub(super) fn permission_rule(id: &str) -> Option<&'static str> {
    match id {
        ID => Some(ALLOW_RULE),
        super::devtools::ID => Some(super::devtools::ALLOW_RULE),
        super::builtin_feedback::ID => Some(super::builtin_feedback::ALLOW_RULE),
        super::builtin_pages::ID => Some(super::builtin_pages::ALLOW_RULE),
        _ => None,
    }
}

/// `cm-hostctl` next to the running daemon, when it is there.
pub(crate) fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "cm-hostctl.exe"
    } else {
        "cm-hostctl"
    };
    let program = std::env::current_exe().ok()?.parent()?.join(name);
    program.is_file().then_some(program)
}

/// The catalog entry for `program`.
pub(crate) fn discovered(program: &Path) -> Discovered {
    let command = program.to_string_lossy().into_owned();
    Discovered {
        id: ID.to_owned(),
        name: NAME.to_owned(),
        scope: Scope::BuiltIn,
        spec: Ok(Spec::Stdio {
            command: command.clone(),
            args: vec!["serve".to_owned()],
            env: Secrets::default(),
        }),
        view: McpTransport::Stdio {
            command,
            args: vec!["serve".to_owned()],
            env_names: Vec::new(),
        },
    }
}

/// Arguments after `serve` for one connection of an account; `lease` is the file every
/// account's connection shares so only one of them moves the pointer and types at a time, and
/// `slots` the folder they share so at most two builds run at once.
pub(crate) fn arguments(
    account: &str,
    state: &Path,
    lease: Option<&Path>,
    slots: Option<&Path>,
    folder: Option<&Path>,
) -> Vec<String> {
    let mut arguments = vec![
        "--account".to_owned(),
        account.to_owned(),
        "--state-dir".to_owned(),
        state.to_string_lossy().into_owned(),
    ];
    if let Some(lease) = lease {
        arguments.push("--input-lease".to_owned());
        arguments.push(lease.to_string_lossy().into_owned());
    }
    if let Some(slots) = slots {
        arguments.push("--build-slots".to_owned());
        arguments.push(slots.to_string_lossy().into_owned());
    }
    if let Some(folder) = folder {
        arguments.push("--cwd".to_owned());
        arguments.push(folder.to_string_lossy().into_owned());
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabling_browser_control_never_grants_the_host_tools() {
        assert_eq!(
            permission_rule(super::super::devtools::ID),
            Some("mcp__cm-chrome-devtools")
        );
        assert_eq!(permission_rule(ID), Some("mcp__host"));
        assert_eq!(
            permission_rule(super::super::builtin_feedback::ID),
            Some("mcp__cm-feedback")
        );
        assert_eq!(
            permission_rule(super::super::builtin_pages::ID),
            Some("mcp__cm-pages")
        );
        assert_eq!(permission_rule("builtin:unrecognized"), None);
    }

    #[test]
    fn passes_the_account_its_state_and_folder() {
        let arguments = arguments(
            "Test1",
            Path::new("/data/instances/x/hostctl"),
            Some(Path::new("/data/run/host-input.lease")),
            Some(Path::new("/data/run/host-builds")),
            Some(Path::new("/Users/me/project")),
        );
        assert_eq!(
            arguments,
            [
                "--account",
                "Test1",
                "--state-dir",
                "/data/instances/x/hostctl",
                "--input-lease",
                "/data/run/host-input.lease",
                "--build-slots",
                "/data/run/host-builds",
                "--cwd",
                "/Users/me/project"
            ]
        );
        assert_eq!(
            super::arguments("Test1", Path::new("/s"), None, None, None).len(),
            4
        );
    }
}
