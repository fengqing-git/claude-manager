//! Conversations a program outside the daemon plays, for the `fake` build run on its own
//! (`cm-daemon run` with `CM_RUNTIME=fake`), as the integration tests play them in-process:
//! `CM_FAKE_CHATS` names a control folder, and the daemon then
//!
//! - has an account and a project folder shared with it ([`seed`]), made once the member is
//!   signed in;
//! - runs `chat.start`'s conversations on its own runners, each host's bridge being
//!   `bridge.pl` (written to `<folder>/bridge.pl`) on `<folder>/<the host id's first 8>/`, and
//!   every `claude` being `claude.pl` on `<folder>` (see the scripts for what they keep and read);
//! - when the daemon has a home of its own (`CM_USER_HOME`), leaves Claude Code's record of each
//!   person's message in that home's `.claude/projects`, as a real `claude` would, and reads the
//!   account's records there ([`records`]): a conversation whose tab closed stays listed. Never
//!   in the person's own home;
//! - counts someone at the keyboard while `<folder>/at-desk` exists ([`desk`]);
//! - reads each account's usage and sign-in from `<folder>/accounts/<name>.json`
//!   (`remote/accounts/fake.rs`).
//!
//! Without the variable nothing here runs. Release builds have none of it: the module, the
//! scripts and the variable's name exist only with the `fake` feature.

mod desk;
mod seed;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_model::Profile;
use cm_platform::{EnvOverride, env_override};

use crate::chat::probe::BridgeProgram;
use crate::daemon::Daemon;
use crate::errors::Chain;

pub(crate) const BRIDGE: &str = include_str!("bridge.pl");
pub(crate) const CLAUDE: &str = include_str!("claude.pl");
/// Where `claude.pl` reads its control folder from.
const CONTROL_MARK: &str = "__CTL__";

/// Turns the played conversations on when `CM_FAKE_CHATS` asks for them; says why not otherwise.
pub(crate) fn start(daemon: &Arc<Daemon>) {
    let Some(requested) = env_override(EnvOverride::FakeChats).filter(|value| !value.is_empty())
    else {
        return;
    };
    let folder = PathBuf::from(requested);
    if daemon.profile() != Profile::Dev || daemon.runtime != cm_proto::RuntimeKind::Fake {
        tracing::warn!("CM_FAKE_CHATS needs the dev profile and the simulated runtime; ignored");
        return;
    }
    if let Err(why) = check_folder(&folder) {
        tracing::warn!(
            why,
            "CM_FAKE_CHATS is not a folder the scripts can use; ignored"
        );
        return;
    }
    if let Err(error) = install(&folder, daemon.paths.data_dir()) {
        tracing::error!(error = %Chain(&error), "could not write the played conversations' scripts");
        return;
    }
    let records = records();
    if records.is_none() {
        tracing::warn!("CM_USER_HOME is not set: the played conversations leave no record");
    }
    crate::chat::probe::run_on_own_runners(daemon, bridge(&folder, records.as_deref()));
    seed::follow(daemon, &folder, records.is_some());
    desk::follow(daemon, &folder);
    crate::remote::accounts::fake::follow(daemon, &folder);
    tracing::warn!(folder = %folder.display(), "conversations are played from a folder (CM_FAKE_CHATS)");
}

/// An absolute path the perl string `claude.pl` keeps it in can hold as it is.
fn check_folder(folder: &Path) -> Result<(), &'static str> {
    let text = folder.to_str().ok_or("not UTF-8")?;
    if !folder.is_absolute() {
        return Err("not absolute");
    }
    if text.contains(['\'', '\\', '\n', '\r']) {
        return Err("holds a quote, a backslash or a line break");
    }
    Ok(())
}

/// The bridge's script in the control folder, and `claude.pl` as the data folder's
/// `SCRIPTED_CLAUDE`, reading the control folder.
fn install(folder: &Path, data: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join("bridge.pl"), BRIDGE)?;
    let claude = data.join(crate::runtime::SCRIPTED_CLAUDE);
    let script = CLAUDE.replace(CONTROL_MARK, &folder.to_string_lossy());
    std::fs::write(&claude, script)?;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755))
}

/// Where the played conversations leave Claude Code's records: the library of the home the
/// daemon was given instead of the person's (`CM_USER_HOME`); none without one.
fn records() -> Option<PathBuf> {
    env_override(EnvOverride::UserHome)
        .filter(|home| Path::new(home).is_absolute())
        .map(|home| Path::new(&home).join(".claude").join("projects"))
}

/// `perl <folder>/bridge.pl <folder>/<host's first 8> [<records>]`, that folder made first.
fn bridge(folder: &Path, records: Option<&Path>) -> BridgeProgram {
    let folder = folder.to_owned();
    let records = records.map(Path::to_owned);
    Arc::new(move |host: &str| {
        let own = folder.join(host.get(..8).unwrap_or(host));
        if let Err(error) = std::fs::create_dir_all(own.join("say")) {
            tracing::warn!(error = %Chain(&error), "could not make a played bridge's folder");
        }
        let mut program = vec![
            "perl".to_owned(),
            folder.join("bridge.pl").to_string_lossy().into_owned(),
            own.to_string_lossy().into_owned(),
        ];
        program.extend(
            records
                .iter()
                .map(|path| path.to_string_lossy().into_owned()),
        );
        program
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_control_folder_is_absolute_and_fits_a_perl_string() {
        assert!(check_folder(Path::new("/Volumes/Data/fc/1/chats")).is_ok());
        assert!(check_folder(Path::new("chats")).is_err());
        assert!(check_folder(Path::new("/tmp/it's")).is_err());
        assert!(check_folder(Path::new("/tmp/a\\b")).is_err());
    }

    #[test]
    fn the_scripts_say_where_they_keep_things() {
        assert!(CLAUDE.contains(CONTROL_MARK));
        assert!(BRIDGE.contains("commands.jsonl") && BRIDGE.contains("'pid'"));
        assert!(CLAUDE.contains("claude-$run.pid"));
    }

    #[test]
    fn the_record_holds_what_the_engine_takes_for_the_persons() {
        let persons = cm_chat::conversation::PERSON_ORIGINS.join(" ");
        assert!(BRIDGE.contains(&format!("qw({persons})")), "{persons}");
    }

    #[test]
    fn each_host_gets_a_folder_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let program = bridge(root.path(), None)("0123456789abcdef");
        let own = root.path().join("01234567");
        assert_eq!(
            program,
            [
                "perl".to_owned(),
                root.path().join("bridge.pl").to_string_lossy().into_owned(),
                own.to_string_lossy().into_owned(),
            ]
        );
        assert!(own.join("say").is_dir());
        let library = root.path().join("home/.claude/projects");
        let program = bridge(root.path(), Some(&library))("0123456789abcdef");
        assert_eq!(
            program.last().map(String::as_str),
            library.to_str(),
            "where the records go"
        );
    }
}
