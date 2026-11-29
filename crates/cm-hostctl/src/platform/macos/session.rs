//! Whether this process can still reach the window server of the login at the screen.
//!
//! A program that outlived the login it started in (the window server restarted after a freeze
//! or a watchdog timeout, and the person logged in again) still belongs to the old login's
//! audit session, and so does everything the daemon starts. The window server turns such a
//! process away, and AppKit then aborts it the moment it registers (`NSApplication
//! sharedApplication`). Asking CoreGraphics about the session does not abort, so this is
//! decided before anything touches AppKit.

use cm_model::LoginSession;
use objc2_core_foundation::{CFDictionary, CFString};
use objc2_core_graphics::CGSessionCopyCurrentDictionary;

use super::cf_values;

/// Keys of the session dictionary that name the window server's audit session. Neither is
/// among the documented keys, so either may be missing; the check then trusts the window
/// server's answer.
const AUDIT_SESSION_KEYS: [&str; 2] = ["kCGSSessionAuditIDKey", "kSCSecuritySessionID"];

/// Whether this process can no longer use the screen until the daemon restarts.
pub(crate) fn is_lost() -> bool {
    let window_server = CGSessionCopyCurrentDictionary().map(|session| audit_session(&session));
    let is_lost = is_lost_for(cm_platform::login_session(), window_server);
    if is_lost {
        tracing::warn!(
            has_window_server = window_server.is_some(),
            "this process can't reach the window server of the login at the screen"
        );
    }
    is_lost
}

fn audit_session(session: &CFDictionary) -> Option<i32> {
    AUDIT_SESSION_KEYS.iter().find_map(|key| {
        let value = cf_values::lookup(session, &CFString::from_static_str(key))?;
        i32::try_from(cf_values::integer(&value)?).ok()
    })
}

/// `window_server` is `None` when there is no window server session to reach, or else the
/// audit session it names, if it names one.
fn is_lost_for(own: Option<LoginSession>, window_server: Option<Option<i32>>) -> bool {
    match window_server {
        None => true,
        Some(None) => false,
        Some(Some(id)) => own.is_some_and(|own| {
            own.is_other_screen_login(LoginSession {
                id,
                is_graphical: true,
            })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: LoginSession = LoginSession {
        id: 103_073,
        is_graphical: true,
    };

    #[test]
    fn a_process_of_the_login_at_the_screen_is_not_lost() {
        assert!(!is_lost_for(Some(SCREEN), Some(Some(SCREEN.id))));
    }

    #[test]
    fn a_process_of_an_earlier_screen_login_is_lost() {
        assert!(is_lost_for(
            Some(LoginSession {
                id: 100_200,
                is_graphical: true,
            }),
            Some(Some(SCREEN.id))
        ));
    }

    #[test]
    fn no_window_server_session_at_all_is_lost() {
        assert!(is_lost_for(Some(SCREEN), None));
        assert!(is_lost_for(None, None));
    }

    #[test]
    fn background_jobs_and_unnamed_sessions_reach_the_window_server() {
        // A launchd job in the background session (measured: audit session 100049, no
        // graphics) is served by the login at the screen.
        let background = LoginSession {
            id: 100_049,
            is_graphical: false,
        };
        assert!(!is_lost_for(Some(background), Some(Some(SCREEN.id))));
        assert!(!is_lost_for(Some(SCREEN), Some(None)));
        assert!(!is_lost_for(None, Some(Some(SCREEN.id))));
    }

    /// Runs in whatever session the tests run in; it must never take a working one for lost.
    #[test]
    #[ignore = "needs a login at the screen: cargo test -p cm-hostctl -- --ignored session"]
    fn the_session_the_tests_run_in_is_not_lost() {
        assert!(!is_lost());
    }
}
