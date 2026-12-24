//! What the app is still wanted for as it ends.

use std::time::Duration;

use cm_desktop_wire::Role;
use cm_model::DesktopApp;

use super::{Linux, screen, window};
use crate::desktop::engine::*;

/// Google Chrome with the window 1.
fn chrome() -> Linux {
    let mut linux = Linux {
        engine: Engine::for_app(DesktopApp::Chrome),
    };
    greet(&mut linux);
    linux.open(1);
    linux
}

fn greet(linux: &mut Linux) {
    linux.engine.hello(screen(2, None), false);
    linux
        .send(&ToHost::Hello {
            version: VERSION,
            app_version: None,
            sound: false,
        })
        .unwrap();
}

/// What Linux is told after the greeting in the next session of `app`, which opens for `links`,
/// until its first window is there.
fn next_session(app: DesktopApp, links: Vec<Link>) -> Vec<ToGuest> {
    let mut linux = Linux {
        engine: Engine::for_app(app),
    };
    for Link { url, from_guest } in links {
        let is_taken = if from_guest {
            linux.engine.guest_link(url, Instant::now())
        } else {
            linux.engine.link(url, false, Instant::now())
        };
        assert!(is_taken);
    }
    greet(&mut linux);
    linux.send(&window(1, Role::Toplevel, None, 0, 0)).unwrap();
    let mut told = linux.guest();
    assert!(matches!(told.remove(0), ToGuest::Hello { .. }));
    told
}

fn goes(linux: &mut Linux, id: WindowId) {
    linux.send(&ToHost::Closed { id }).unwrap();
}

/// The app is over in Linux: what the next session does.
fn exits(linux: &mut Linux) -> Wanted {
    linux.effects();
    linux.send(&ToHost::Exited { code: Some(0) }).unwrap();
    assert_eq!(linux.effects(), [Effect::Leaving]);
    linux.engine.take_wanted()
}

fn page(name: &str) -> String {
    format!("https://example.com/{name}")
}

async fn after(milliseconds: u64) {
    tokio::time::advance(Duration::from_millis(milliseconds)).await;
}

#[tokio::test(start_paused = true)]
async fn an_app_nobody_asks_for_again_stays_closed() {
    let mut linux = chrome();
    linux.engine.close_requested(1, Instant::now());
    goes(&mut linux, 1);
    assert!(exits(&mut linux).is_nothing());
}

#[tokio::test(start_paused = true)]
async fn an_app_asked_for_without_a_window_is_wanted_until_one_shows() {
    let mut linux = chrome();
    goes(&mut linux, 1);
    linux.engine.opened(Instant::now());
    linux.engine.activate();
    assert_eq!(exits(&mut linux), Wanted::asked());

    let mut linux = chrome();
    goes(&mut linux, 1);
    linux.engine.opened(Instant::now());
    linux.engine.activate();
    assert!(linux.engine.link(page("a"), true, Instant::now()));
    linux.open(2);
    goes(&mut linux, 2);
    assert!(exits(&mut linux).is_nothing(), "it had its window");
}

#[tokio::test(start_paused = true)]
async fn a_click_as_the_last_window_closes_asks_for_the_app_again() {
    for (before, takes, is_asked) in [(100, 100, true), (3000, 100, false), (100, 3000, false)] {
        let mut linux = chrome();
        linux.engine.close_requested(1, Instant::now());
        after(before).await;
        linux.engine.opened(Instant::now());
        linux.engine.asked_with_windows(Instant::now());
        after(takes).await;
        linux.effects();
        goes(&mut linux, 1);
        assert_eq!(
            linux.guest().contains(&ToGuest::Activate),
            is_asked,
            "{before} ms after closing, {takes} ms before it went"
        );
        assert_eq!(exits(&mut linux).is_asked, is_asked);
    }
}

#[tokio::test(start_paused = true)]
async fn links_that_showed_no_window_are_for_the_next_session() {
    // As the last window was going, and once it was gone.
    let mut linux = chrome();
    linux.engine.close_requested(1, Instant::now());
    assert!(linux.engine.link(page("a"), true, Instant::now()));
    goes(&mut linux, 1);
    assert!(linux.engine.guest_link(page("b"), Instant::now()));
    let wanted = exits(&mut linux);
    assert_eq!(
        wanted.links,
        [
            Link {
                url: page("a"),
                from_guest: false,
            },
            Link {
                url: page("b"),
                from_guest: true,
            },
        ]
    );
    assert!(wanted.is_persons());
    let pages = ["a", "b"].map(|name| ToGuest::OpenPage { url: page(name) });
    assert_eq!(next_session(DesktopApp::Chrome, wanted.links), pages);

    // One that opened in the window there was, which the person closed later.
    let mut linux = chrome();
    assert!(linux.engine.link(page("a"), true, Instant::now()));
    after(500).await;
    linux.engine.close_requested(1, Instant::now());
    goes(&mut linux, 1);
    assert!(exits(&mut linux).is_nothing());
}

#[tokio::test(start_paused = true)]
async fn a_conversation_goes_with_claude_desktop_to_its_next_session() {
    let conversation = "claude://resume?session=00000000-0000-4000-8000-000000000001";
    let mut linux = Linux::new();
    linux.open(1);
    goes(&mut linux, 1);
    assert!(
        linux
            .engine
            .link(conversation.to_owned(), true, Instant::now())
    );
    let wanted = exits(&mut linux);
    assert_eq!(wanted.links.len(), 1);
    assert_eq!(wanted.links[0].url, conversation);
    let url = conversation.to_owned();
    assert_eq!(
        next_session(DesktopApp::Claude, wanted.links),
        [ToGuest::OpenUri { url }]
    );
}

#[tokio::test(start_paused = true)]
async fn an_app_that_never_had_a_window_is_not_tried_again() {
    let mut linux = Linux::new();
    linux.engine.opened(Instant::now());
    assert!(exits(&mut linux).is_nothing());
}

#[tokio::test(start_paused = true)]
async fn closing_every_window_twice_gives_the_app_up() {
    let mut linux = chrome();
    linux.open(2);
    for id in [1, 2] {
        linux.engine.close_requested(id, Instant::now());
        after(3000).await;
        assert!(!linux.engine.is_given_up(), "a window is still there");
        linux.engine.close_requested(id, Instant::now());
    }
    assert!(linux.engine.is_given_up());

    // A window that could not be shown here is one nobody closed.
    let mut linux = chrome();
    linux.open(2);
    linux.engine.abandon(2);
    linux.engine.close_requested(1, Instant::now());
    after(3000).await;
    linux.engine.close_requested(1, Instant::now());
    assert!(!linux.engine.is_given_up());
}

#[tokio::test(start_paused = true)]
async fn an_app_that_was_told_to_stay_is_not_given_up() {
    // The second window asks whether to quit with a download unfinished.
    let mut linux = chrome();
    linux.engine.close_requested(1, Instant::now());
    linux.open(2);
    after(3000).await;
    linux.engine.close_requested(1, Instant::now());
    goes(&mut linux, 2);
    assert!(!linux.engine.is_given_up());
}
