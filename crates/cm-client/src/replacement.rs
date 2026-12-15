//! When a client stops the daemon that welcomed it and starts its own instead.

use std::sync::atomic::{AtomicBool, Ordering};

use cm_model::LoginSession;
use cm_proto::{ClientKind, Welcome};

use crate::options::{ConnectOptions, Replace};

/// Set once this process has replaced a daemon from another login, which it does at most once:
/// the daemon it starts inherits its login, so a second one would mean something else is wrong,
/// and restarting over and over would only keep accounts from starting.
static HAS_LEFT_OTHER_LOGIN: AtomicBool = AtomicBool::new(false);

/// Why a client stops the daemon that welcomed it and starts its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Replacement {
    /// An update replaced its program since it started.
    Outdated,
    /// It started in an earlier login at the screen (see [`is_from_other_login`]).
    OtherLogin,
}

pub(crate) fn may_replace(options: &ConnectOptions, busy: bool) -> bool {
    options.startable_program().is_some()
        && match options.replace {
            Replace::Never => false,
            Replace::WhenIdle => !busy,
            Replace::Always => true,
        }
}

pub(crate) fn replacement(
    options: &ConnectOptions,
    welcome: &Welcome,
    own: Option<LoginSession>,
) -> Option<Replacement> {
    if welcome.outdated && may_replace(options, welcome.busy) {
        Some(Replacement::Outdated)
    } else if is_from_other_login(options, welcome, own) {
        Some(Replacement::OtherLogin)
    } else {
        None
    }
}

/// A daemon that outlived the login it started in (the window server restarted and the person
/// logged in again): the window server turns away the programs it starts, so it can't check or
/// control this computer. The app, which always runs in the current login at the screen, moves
/// it into its own, and only while no account runs; with accounts running the app says so
/// instead. The command line never does: it may run over SSH or as someone else.
fn is_from_other_login(
    options: &ConnectOptions,
    welcome: &Welcome,
    own: Option<LoginSession>,
) -> bool {
    options.client == ClientKind::Gui
        && !welcome.busy
        && may_replace(options, false)
        && welcome
            .login
            .zip(own)
            .is_some_and(|(daemon, own)| daemon.is_other_screen_login(own))
}

/// Whether this process may still replace a daemon from another login; true only the first
/// time it asks.
pub(crate) fn take_other_login_turn() -> bool {
    !HAS_LEFT_OTHER_LOGIN.swap(true, Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use cm_model::{Language, Profile};

    use super::*;

    const APP_LOGIN: LoginSession = LoginSession {
        id: 200,
        is_graphical: true,
    };
    const EARLIER_LOGIN: LoginSession = LoginSession {
        id: 100,
        is_graphical: true,
    };

    fn options(client: ClientKind, replace: Replace) -> ConnectOptions {
        ConnectOptions {
            client,
            socket: PathBuf::from("/nonexistent/daemon.sock"),
            daemon_program: Some(PathBuf::from("/nonexistent/cm-daemon")),
            start_timeout: Duration::from_secs(1),
            replace,
        }
    }

    fn welcome(login: Option<LoginSession>, busy: bool) -> Welcome {
        Welcome {
            protocol: cm_proto::PROTOCOL_VERSION,
            daemon_version: cm_proto::VERSION.to_owned(),
            pid: 4242,
            profile: Profile::Dev,
            language: Language::En,
            outdated: false,
            busy,
            login,
        }
    }

    #[test]
    fn the_app_replaces_an_idle_daemon_from_an_earlier_screen_login() {
        let app = options(ClientKind::Gui, Replace::Always);
        assert_eq!(
            replacement(&app, &welcome(Some(EARLIER_LOGIN), false), Some(APP_LOGIN)),
            Some(Replacement::OtherLogin)
        );
        // Running accounts would stop: the app explains instead, even though it may replace
        // an outdated daemon that runs them.
        assert_eq!(
            replacement(&app, &welcome(Some(EARLIER_LOGIN), true), Some(APP_LOGIN)),
            None
        );
    }

    #[test]
    fn a_daemon_in_this_login_or_outside_screen_logins_is_kept() {
        let app = options(ClientKind::Gui, Replace::Always);
        for (daemon, own) in [
            (Some(APP_LOGIN), Some(APP_LOGIN)),
            // Started over SSH or as a background job: it reaches the window server.
            (
                Some(LoginSession {
                    id: 100,
                    is_graphical: false,
                }),
                Some(APP_LOGIN),
            ),
            // Older daemons and other systems do not say.
            (None, Some(APP_LOGIN)),
            (Some(EARLIER_LOGIN), None),
        ] {
            assert_eq!(
                replacement(&app, &welcome(daemon, false), own),
                None,
                "{daemon:?} {own:?}"
            );
        }
    }

    #[test]
    fn only_the_app_that_may_replace_moves_the_daemon_into_its_login() {
        let earlier = welcome(Some(EARLIER_LOGIN), false);
        for (client, replace) in [
            (ClientKind::Cli, Replace::WhenIdle),
            (ClientKind::Cli, Replace::Always),
            (ClientKind::Gui, Replace::Never),
        ] {
            assert_eq!(
                replacement(&options(client, replace), &earlier, Some(APP_LOGIN)),
                None,
                "{client:?} {replace:?}"
            );
        }
        let mut without_program = options(ClientKind::Gui, Replace::Always);
        without_program.daemon_program = None;
        assert_eq!(
            replacement(&without_program, &earlier, Some(APP_LOGIN)),
            None
        );
    }

    #[test]
    fn an_outdated_daemon_is_replaced_as_before() {
        let outdated = Welcome {
            outdated: true,
            ..welcome(Some(APP_LOGIN), true)
        };
        assert_eq!(
            replacement(
                &options(ClientKind::Gui, Replace::Always),
                &outdated,
                Some(APP_LOGIN)
            ),
            Some(Replacement::Outdated)
        );
        assert_eq!(
            replacement(
                &options(ClientKind::Cli, Replace::WhenIdle),
                &outdated,
                Some(APP_LOGIN)
            ),
            None
        );
    }
}
