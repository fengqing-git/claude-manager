//! Google Chrome's sessions: web pages, and windows as browsing opens them.

use cm_desktop_wire::{Role, ToGuest, ToHost, VERSION, WindowAction, encode};
use cm_model::DesktopApp;
use tokio::time::Instant;

use super::screen;
use crate::desktop::engine::*;
use crate::desktop::surfaces::MAX_TOPLEVELS;

fn engine(app: DesktopApp) -> Engine {
    Engine::for_app(app)
}

/// What the engine asked to be sent to Linux since the last call, hello left out.
fn sent(engine: &mut Engine) -> Vec<ToGuest> {
    engine
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Guest(ToGuest::Hello { .. }) => None,
            Effect::Guest(message) => Some(message),
            _ => None,
        })
        .collect()
}

fn receive(engine: &mut Engine, message: &ToHost) -> bool {
    engine
        .receive_bytes(&encode(message, &[]).unwrap(), Instant::now())
        .is_ok()
}

fn greet(engine: &mut Engine) {
    engine.hello(screen(2, None), false);
    assert!(receive(
        engine,
        &ToHost::Hello {
            version: VERSION,
            app_version: None,
            sound: false,
        }
    ));
}

fn toplevel(id: u32) -> ToHost {
    ToHost::Window {
        id,
        role: Role::Toplevel,
        parent: None,
        x: 0,
        y: 0,
        width: 800,
        height: 600,
    }
}

fn page(url: &str) -> ToGuest {
    ToGuest::OpenPage {
        url: url.to_owned(),
    }
}

#[tokio::test(start_paused = true)]
async fn chrome_takes_pages_before_it_has_a_window() {
    let mut chrome = engine(DesktopApp::Chrome);
    // Before Linux is greeted they wait, and follow the greeting.
    assert!(chrome.link("https://example.com/a".into(), false, Instant::now()));
    assert!(chrome.take_effects().is_empty());
    chrome.hello(screen(2, None), false);
    let effects = chrome.take_effects();
    assert!(matches!(effects[0], Effect::Guest(ToGuest::Hello { .. })));
    assert_eq!(effects[1], Effect::Guest(page("https://example.com/a")));
    assert_eq!(effects.len(), 2);
    // Greeted, with no window yet and the same link again: both go.
    for _ in 0..2 {
        assert!(chrome.link("http://localhost:5173/".into(), false, Instant::now()));
        assert_eq!(sent(&mut chrome), [page("http://localhost:5173/")]);
    }
}

#[tokio::test(start_paused = true)]
async fn chrome_takes_web_pages_and_files_only_and_only_a_few_at_once() {
    let mut chrome = engine(DesktopApp::Chrome);
    greet(&mut chrome);
    chrome.take_effects();
    let file = "file:///Users/me/site/a%20b.html";
    assert!(chrome.link(file.into(), false, Instant::now()));
    assert_eq!(sent(&mut chrome), [page(file)]);
    for refused in [
        "claude://login",
        "file://server/share/a.html",
        "file:///Users/me/../other/a.html",
        "https://",
        "https://a b",
    ] {
        assert!(
            !chrome.link(refused.into(), false, Instant::now()),
            "{refused}"
        );
    }
    assert!(chrome.take_effects().is_empty());
    let taken = (0..100)
        .filter(|n| chrome.link(format!("https://example.com/{n}"), false, Instant::now()))
        .count();
    assert!((8..=32).contains(&taken), "{taken}");
}

fn created(effects: &[Effect], id: u32) -> Option<(bool, bool)> {
    effects.iter().find_map(|effect| match effect {
        Effect::Native(created, Native::Create { focus, awaited, .. }) if *created == id => {
            Some((*focus, *awaited))
        }
        _ => None,
    })
}

#[tokio::test(start_paused = true)]
async fn chrome_the_person_opened_comes_forward_though_linuxs_page_came_first() {
    // Opened for the person, as every session starts; a page from Linux reaches it first.
    let mut chrome = engine(DesktopApp::Chrome);
    chrome.opened(Instant::now());
    assert!(chrome.guest_link("https://example.com/a".into(), Instant::now()));
    greet(&mut chrome);
    assert!(receive(&mut chrome, &toplevel(1)));
    assert_eq!(created(&chrome.take_effects(), 1), Some((true, true)));

    // A first install outlasts the moment the focus is allowed: the window is still the one
    // the person waits for, which comes forward if they are still in this app.
    let mut chrome = engine(DesktopApp::Chrome);
    chrome.opened(Instant::now());
    assert!(chrome.guest_link("https://example.com/a".into(), Instant::now()));
    tokio::time::advance(std::time::Duration::from_secs(120)).await;
    greet(&mut chrome);
    assert!(receive(&mut chrome, &toplevel(1)));
    assert_eq!(created(&chrome.take_effects(), 1), Some((false, true)));
    // Only the first: what opens next is Chrome's own.
    assert!(receive(&mut chrome, &toplevel(2)));
    assert_eq!(created(&chrome.take_effects(), 2), Some((false, false)));
}

#[tokio::test(start_paused = true)]
async fn pages_asked_for_in_linux_never_raise_or_focus_the_session() {
    let mut chrome = engine(DesktopApp::Chrome);
    chrome.opened(Instant::now());
    greet(&mut chrome);
    assert!(receive(&mut chrome, &toplevel(1)));
    chrome.take_effects();
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    // Neither raised nor focused: the window only asks for attention.
    assert!(chrome.guest_link("https://example.com/b".into(), Instant::now()));
    let effects = chrome.take_effects();
    assert!(!effects.contains(&Effect::Raise));
    assert!(effects.contains(&Effect::Native(1, Native::Attention)));
    assert!(effects.contains(&Effect::Guest(page("https://example.com/b"))));
    // Chrome bringing its window up for the page does not either.
    assert!(receive(
        &mut chrome,
        &ToHost::Request {
            id: 1,
            action: WindowAction::Activate,
        }
    ));
    assert_eq!(
        chrome.take_effects(),
        [Effect::Native(1, Native::Attention)]
    );
    // Every window closed, Chrome still running: one it opens for Linux's page stays behind,
    // even with the person in this app.
    assert!(receive(&mut chrome, &ToHost::Closed { id: 1 }));
    assert!(chrome.guest_link("https://example.com/c".into(), Instant::now()));
    assert!(receive(&mut chrome, &toplevel(2)));
    let effects = chrome.take_effects();
    assert_eq!(created(&effects, 2), Some((false, false)));
    assert!(!effects.contains(&Effect::Raise));
    // The person's own page raises.
    assert!(chrome.link("https://example.com/d".into(), false, Instant::now()));
    assert!(chrome.take_effects().contains(&Effect::Raise));
}

/// A session in a linked window, whose daemon may be anybody's program.
fn guarded(app: DesktopApp) -> Engine {
    let mut engine = engine(app);
    engine.intent = Intent::new(true);
    engine
}

#[tokio::test(start_paused = true)]
async fn a_linked_windows_daemon_cannot_bring_the_session_forward_with_links() {
    let mut chrome = guarded(DesktopApp::Chrome);
    greet(&mut chrome);
    assert!(receive(&mut chrome, &toplevel(1)));
    chrome.take_effects();
    // The person is in another program. However many links the daemon calls theirs, each only
    // goes to Linux, and a window that opens right after stays behind.
    for id in 2..6 {
        let url = format!("https://example.com/{id}");
        assert!(chrome.link(url.clone(), false, Instant::now()));
        assert!(receive(&mut chrome, &toplevel(id)));
        let effects = chrome.take_effects();
        assert!(effects.contains(&Effect::Guest(page(&url))));
        assert!(!effects.contains(&Effect::Raise));
        assert_eq!(created(&effects, id), Some((false, false)));
        tokio::time::advance(std::time::Duration::from_secs(4)).await;
    }
    // Nor does one make the next window the one the person waits for.
    for id in 1..6 {
        assert!(receive(&mut chrome, &ToHost::Closed { id }));
    }
    assert!(chrome.link("https://example.com/6".into(), false, Instant::now()));
    assert!(receive(&mut chrome, &toplevel(6)));
    assert_eq!(created(&chrome.take_effects(), 6), Some((false, false)));
}

#[tokio::test(start_paused = true)]
async fn a_link_clicked_in_a_linked_window_brings_its_chrome_up() {
    let mut chrome = guarded(DesktopApp::Chrome);
    greet(&mut chrome);
    assert!(receive(&mut chrome, &toplevel(1)));
    chrome.take_effects();
    // Clicked in Claude Desktop, whose window has the focus: another session of this program.
    assert!(chrome.link("https://example.com/a".into(), true, Instant::now()));
    assert!(chrome.take_effects().contains(&Effect::Raise));
    assert!(receive(&mut chrome, &toplevel(2)));
    assert_eq!(created(&chrome.take_effects(), 2), Some((true, false)));
}

#[tokio::test(start_paused = true)]
async fn claude_desktop_is_never_sent_a_page() {
    let mut claude = engine(DesktopApp::Claude);
    greet(&mut claude);
    claude.take_effects();
    assert!(!claude.link("https://example.com/".into(), false, Instant::now()));
    assert!(sent(&mut claude).is_empty());
}

#[tokio::test(start_paused = true)]
async fn browsing_windows_never_end_a_chrome_session() {
    let many = u32::try_from(MAX_TOPLEVELS).unwrap() * 4;
    // A restored session opens them all at once.
    let mut chrome = engine(DesktopApp::Chrome);
    greet(&mut chrome);
    for id in 1..=many {
        assert!(receive(&mut chrome, &toplevel(id)), "window {id}");
    }
    let created = chrome
        .take_effects()
        .into_iter()
        .filter(|effect| matches!(effect, Effect::Native(_, Native::Create { .. })))
        .count();
    assert_eq!(created, usize::try_from(many).unwrap());
    // Claude Desktop's limits are as before.
    let mut claude = engine(DesktopApp::Claude);
    greet(&mut claude);
    let refused = (1..=many).any(|id| !receive(&mut claude, &toplevel(id)));
    assert!(refused);
}
