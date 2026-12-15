//! The desktop sessions' part in asking about an app another app shows (`elsewhere`).

use cm_model::InstanceId;
use serde_json::json;

use super::*;
use crate::desktop::elsewhere::PendingPages;
use crate::desktop::elsewhere::commands::leave_there;

fn refusal() -> ApiError {
    ApiError::new(
        ErrorCode::Busy,
        "Google Chrome is already open for this account",
    )
    .with_param("account", "w1")
}

/// An open of `key` that ended as `error` says.
fn not_opened(sessions: &DesktopSessions, key: AppKey, error: ApiError) {
    let Opening::New(number, _commands) = sessions.begin(key) else {
        panic!("a new session");
    };
    let (status, _) = elsewhere::not_opened(key, &Command::Open, error);
    assert!(sessions.settle(key, number, status));
}

#[test]
fn keeps_a_refusal_until_the_person_answered_it() {
    let sessions = DesktopSessions::new();
    let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
    not_opened(&sessions, key, ApiError::disconnected());
    assert!(!sessions.forget_refusal(key), "another failure stays");

    not_opened(&sessions, key, refusal());
    assert_eq!(
        sessions.statuses().len(),
        1,
        "for a main window that was not listening yet"
    );
    assert!(sessions.forget_refusal(key));
    assert!(sessions.statuses().is_empty());
    assert!(!sessions.forget_refusal(key), "once");

    let Opening::New(..) = sessions.begin(key) else {
        panic!("a new session");
    };
    assert!(!sessions.forget_refusal(key), "one opening stays");
}

/// A link clicked while Chrome was open elsewhere, then Cancel: taking Chrome over later, for
/// the Chrome button, opens Chrome alone.
#[test]
fn leaving_chrome_there_forgets_the_page_that_waited_for_it() {
    let (sessions, pages) = (DesktopSessions::new(), PendingPages::default());
    let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
    not_opened(&sessions, key, refusal());
    let page = json!({"instance": key.instance, "url": "https://a.test/"});
    pages.keep(key.instance, "browser.open", page);
    assert!(leave_there(&sessions, &pages, key));
    assert!(sessions.statuses().is_empty());
    assert_eq!(pages.take(key.instance, tokio::time::Instant::now()), None);
    assert!(
        !leave_there(&sessions, &pages, key),
        "nothing more to forget"
    );
}
