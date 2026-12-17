use super::*;

#[test]
fn only_web_pages_and_claudes_links_are_taken_from_linux() {
    assert!(matches!(
        Asked::read("https://example.com/a?b=c"),
        Some(Asked::Page(_))
    ));
    assert!(matches!(
        Asked::read("http://localhost:5173/"),
        Some(Asked::Page(_))
    ));
    assert!(matches!(
        Asked::read("claude://login/callback?code=x"),
        Some(Asked::Claude(_))
    ));
    for link in [
        "",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "mailto:someone@example.com",
        "https://user:secret@example.com/",
        "https://example.com/ a",
    ] {
        assert!(Asked::read(link).is_none(), "{link}");
    }
}

#[test]
fn the_server_decides_unless_the_daemon_was_started_with_a_choice() {
    let supported = cfg!(any(target_os = "macos", windows));
    assert_eq!(wanted(GuestBrowserChoice::Server, true), supported);
    assert!(!wanted(GuestBrowserChoice::Server, false));
    assert_eq!(wanted(GuestBrowserChoice::Always, false), supported);
    assert!(!wanted(GuestBrowserChoice::Never, true));
}

#[tokio::test]
async fn clients_hear_of_a_change_once() {
    let events = EventBus::new();
    let mut heard = events.subscribe();
    let logins = Logins::new(
        events.clone(),
        cm_model::Profile::Dev,
        std::sync::Arc::new(|_, _| Ok(())),
    );
    let browser = GuestBrowser::new(events, logins, GuestBrowserChoice::Server, false);
    assert!(!browser.is_active());
    assert_eq!(browser.follow_switch(false), None);
    let supported = cfg!(any(target_os = "macos", windows));
    assert_eq!(browser.follow_switch(true), supported.then_some(true));
    assert_eq!(browser.follow_switch(true), None);
    if supported {
        assert!(browser.is_active());
        assert!(matches!(
            heard.try_recv(),
            Ok(Event::GuestBrowser(GuestBrowserState { is_active: true }))
        ));
        assert!(heard.try_recv().is_err(), "once");
    }
}
