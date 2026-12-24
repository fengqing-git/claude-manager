//! What a Linux that misbehaves on purpose can and can't make this computer do.

use std::time::Duration;

use cm_desktop_wire::{FrameRect, Role, WindowAction, encode, pack_rect};
use serde_json::json;

use super::{Linux, frame, state, whole_frame, window};
use crate::desktop::engine::*;
use crate::desktop::surfaces::MAX_TOPLEVELS;

/// A frame of `width` × `height` buffer pixels at `scale` with one 2×2 rectangle.
fn frame_of(id: WindowId, scale: u32, width: u32, height: u32) -> (ToHost, Vec<u8>) {
    let block = pack_rect(&[1; 2 * 2 * 4]);
    let message = ToHost::Frame {
        id,
        serial: 1,
        scale,
        scale_120: None,
        width,
        height,
        rects: vec![FrameRect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            len: u32::try_from(block.len()).unwrap(),
        }],
    };
    (message, block)
}

fn popup(id: WindowId, parent: WindowId, width: u32, height: u32) -> ToHost {
    ToHost::Window {
        id,
        role: Role::Popup,
        parent: Some(parent),
        x: 0,
        y: 0,
        width,
        height,
    }
}

#[tokio::test(start_paused = true)]
async fn never_takes_a_closed_windows_id_for_a_new_one() {
    let mut linux = Linux::new();
    linux.open(5);
    // In one batch, as a Linux reusing the id would send it.
    let bytes = [
        encode(&ToHost::Closed { id: 5 }, &[]).unwrap(),
        encode(&window(5, Role::Toplevel, None, 0, 0), &[]).unwrap(),
    ]
    .concat();
    assert!(matches!(
        linux.engine.receive_bytes(&bytes, Instant::now()),
        Err(Violation::Rule("a window id used again"))
    ));
}

#[tokio::test(start_paused = true)]
async fn paces_and_caps_the_toplevels_linux_opens() {
    let mut linux = Linux::new();
    let burst = 6;
    for id in 1..=burst {
        linux.open(id);
    }
    assert!(
        linux
            .send(&window(burst + 1, Role::Toplevel, None, 0, 0))
            .is_err(),
        "too fast"
    );
    let mut linux = Linux::new();
    let mut id = 0;
    while id < u32::try_from(MAX_TOPLEVELS).unwrap() {
        id += 1;
        linux.open(id);
        tokio::time::advance(Duration::from_secs(3)).await;
    }
    assert!(
        linux
            .send(&window(id + 1, Role::Toplevel, None, 0, 0))
            .is_err(),
        "over the cap however slowly"
    );
}

#[tokio::test(start_paused = true)]
async fn refuses_a_frame_larger_than_its_window() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.send(&popup(2, 1, 200, 200)).unwrap();
    let (message, payload) = frame_of(2, 2, 16_384, 16_384);
    assert!(matches!(
        linux.send_with(&message, &payload),
        Err(Violation::Rule("a frame larger than its window"))
    ));

    let mut linux = Linux::new();
    linux.open(1);
    linux.send(&popup(2, 1, 200, 200)).unwrap();
    let (message, payload) = frame_of(2, 4, 800, 800);
    assert!(
        linux.send_with(&message, &payload).is_err(),
        "a scale Linux was never told"
    );

    let mut linux = Linux::new();
    linux.open(1);
    linux.send(&popup(2, 1, 200, 200)).unwrap();
    let (message, payload) = frame_of(2, 2, 400, 400);
    assert!(linux.send_with(&message, &payload).is_ok(), "its own size");
    // A toplevel may draw at the size this computer configured before Linux says so.
    linux
        .engine
        .native_state(1, state(1000, 700), Instant::now());
    let (message, payload) = frame_of(1, 2, 2000, 1400);
    assert!(linux.send_with(&message, &payload).is_ok());
}

#[tokio::test(start_paused = true)]
async fn changes_a_window_once_for_a_burst_of_titles() {
    let mut linux = Linux::new();
    linux.open(1);
    let bytes: Vec<u8> = (0..50)
        .flat_map(|index| {
            encode(
                &ToHost::Title {
                    id: 1,
                    title: format!("title {index}"),
                },
                &[],
            )
            .unwrap()
        })
        .collect();
    linux.engine.receive_bytes(&bytes, Instant::now()).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Native(1, Native::Title("title 49".to_owned()))]
    );
}

#[tokio::test(start_paused = true)]
async fn lets_a_flood_of_window_changes_out_at_its_budget() {
    let mut linux = Linux::new();
    linux.open(1);
    let mut changes = 0;
    for index in 0..200 {
        linux
            .send(&ToHost::Title {
                id: 1,
                title: format!("{index}"),
            })
            .unwrap();
        changes += linux.effects().len();
    }
    assert!(changes <= 10, "{changes} changes in no time at all");
    let wake = linux
        .engine
        .wake_at(Instant::now())
        .expect("the last title waits");
    tokio::time::advance(wake - Instant::now()).await;
    linux.engine.tick(Instant::now());
    assert_eq!(
        linux.effects(),
        [Effect::Native(1, Native::Title("199".to_owned()))],
        "the latest title, once its turn comes"
    );
}

#[tokio::test(start_paused = true)]
async fn changes_the_window_state_only_right_after_the_persons_input() {
    let mut linux = Linux::new();
    linux.open(1);
    let fullscreen = ToHost::Request {
        id: 1,
        action: WindowAction::Fullscreen,
    };
    linux.send(&fullscreen).unwrap();
    assert!(linux.effects().is_empty(), "nobody asked");
    linux
        .input(1, json!([{"type": "key", "code": 33, "pressed": true}]))
        .unwrap();
    linux.effects();
    linux.send(&fullscreen).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Native(1, Native::Act(WindowAction::Fullscreen))]
    );
    tokio::time::advance(Duration::from_secs(6)).await;
    linux.send(&fullscreen).unwrap();
    assert!(linux.effects().is_empty(), "too long after");
}

#[tokio::test(start_paused = true)]
async fn takes_the_focus_only_while_the_person_uses_the_session() {
    let mut linux = Linux::new();
    linux.open(1);
    let activate = ToHost::Request {
        id: 1,
        action: WindowAction::Activate,
    };
    linux.send(&activate).unwrap();
    assert_eq!(linux.effects(), [Effect::Native(1, Native::Attention)]);
    linux.engine.opened(Instant::now());
    linux.send(&activate).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Native(1, Native::Act(WindowAction::Activate))]
    );
    linux.send(&window(2, Role::Toplevel, None, 0, 0)).unwrap();
    assert!(linux.effects().contains(&Effect::Native(
        2,
        Native::Create {
            width: 800,
            height: 600,
            focus: true,
            awaited: false
        }
    )));
    tokio::time::advance(Duration::from_secs(10)).await;
    linux.send(&window(3, Role::Toplevel, None, 0, 0)).unwrap();
    assert!(linux.effects().contains(&Effect::Native(
        3,
        Native::Create {
            width: 800,
            height: 600,
            focus: false,
            awaited: false
        }
    )));
}

#[tokio::test(start_paused = true)]
async fn copies_only_while_a_window_of_the_session_has_the_focus() {
    let mut linux = Linux::new();
    linux.open(1);
    linux
        .input(1, json!([{"type": "key", "code": 46, "pressed": true}]))
        .unwrap();
    linux.effects();
    let copy = ToHost::Clipboard {
        text: "x".to_owned(),
    };
    linux.send(&copy).unwrap();
    assert!(linux.effects().is_empty());
    linux.engine.focus(1, true);
    linux.effects();
    linux.send(&copy).unwrap();
    assert_eq!(linux.effects(), [Effect::Clipboard("x".to_owned())]);
}

#[tokio::test(start_paused = true)]
async fn closes_a_window_here_when_linux_ignores_a_second_request() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    let (message, payload) = frame(1, 1);
    linux.send_with(&message, &payload).unwrap();
    linux.effects();
    linux.engine.close_requested(1, Instant::now());
    assert_eq!(linux.guest(), [ToGuest::CloseRequest { id: 1 }]);
    linux.engine.close_requested(1, Instant::now());
    assert!(linux.effects().is_empty(), "a double click asks once");
    tokio::time::advance(Duration::from_secs(3)).await;
    linux.engine.close_requested(1, Instant::now());
    let effects = linux.effects();
    assert!(effects.contains(&Effect::Native(1, Native::Destroy)));
    assert!(effects.contains(&Effect::Guest(ToGuest::FrameDone { id: 1, serial: 1 })));
    // Linux goes on drawing it: answered at once, shown nowhere, and nothing else of it.
    let (message, payload) = frame(1, 2);
    linux.send_with(&message, &payload).unwrap();
    linux
        .send(&ToHost::Title {
            id: 1,
            title: "still here".to_owned(),
        })
        .unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Guest(ToGuest::FrameDone { id: 1, serial: 2 })]
    );
    assert!(!linux.engine.attach(1, Instant::now()));
    linux.send(&ToHost::Closed { id: 1 }).unwrap();
    assert_eq!(linux.effects(), [Effect::Native(1, Native::Destroy)]);
}

#[tokio::test(start_paused = true)]
async fn a_window_closed_here_alone_opens_again_when_the_person_asks() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.open(2);
    let title = ToHost::Title {
        id: 1,
        title: "a chat".to_owned(),
    };
    linux.send(&title).unwrap();
    linux.attach(1);
    linux
        .engine
        .native_state(1, state(800, 600), Instant::now());
    assert!(!linux.engine.bring_back(Instant::now()), "they are there");

    // The person closed one twice; the other could not be shown and never had a page.
    linux.engine.close_requested(1, Instant::now());
    tokio::time::advance(Duration::from_secs(3)).await;
    linux.engine.close_requested(1, Instant::now());
    assert!(!linux.engine.bring_back(Instant::now()), "one is there");
    linux.engine.abandon(2);
    let (message, payload) = whole_frame(2, 1);
    linux.send_with(&message, &payload).unwrap();
    linux.effects();

    linux.engine.opened(Instant::now());
    assert!(linux.engine.bring_back(Instant::now()));
    let create = Native::Create {
        width: 800,
        height: 600,
        focus: true,
        awaited: true,
    };
    let created = linux.effects();
    let [Effect::Native(1, first), Effect::Native(2, second)] = &created[..] else {
        panic!("two native windows: {created:?}");
    };
    assert_eq!((first, second), (&create, &create));
    linux.engine.tick(Instant::now());
    let title = Native::Title("a chat".to_owned());
    assert_eq!(linux.effects(), [Effect::Native(1, title)]);

    for id in [1, 2] {
        linux
            .engine
            .native_state(id, state(800, 600), Instant::now());
        linux.effects();
        let effects = linux.attach(id);
        assert!(
            effects.iter().any(|effect| matches!(
                effect,
                Effect::Guest(ToGuest::Configure { id: drawn, .. }) if *drawn == id
            )),
            "Linux draws window {id} whole again"
        );
        let (message, payload) = frame(id, 7);
        linux.send_with(&message, &payload).unwrap();
        let answered = ToGuest::FrameDone { id, serial: 7 };
        assert_eq!(linux.guest(), [answered], "a part of what is not there");
        let (message, payload) = whole_frame(id, 8);
        linux.send_with(&message, &payload).unwrap();
        assert!(matches!(linux.effects()[..], [Effect::Frame(..)]));
    }

    // It closes as before: Linux is asked first.
    linux.engine.close_requested(1, Instant::now());
    assert_eq!(linux.guest(), [ToGuest::CloseRequest { id: 1 }]);
    assert!(!linux.engine.is_given_up());
}

#[tokio::test(start_paused = true)]
async fn a_window_brought_back_can_be_given_up_again() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.engine.focus(1, true);
    for _ in 0..2 {
        assert!(!linux.engine.is_given_up());
        linux.engine.close_requested(1, Instant::now());
        tokio::time::advance(Duration::from_secs(3)).await;
        linux.engine.close_requested(1, Instant::now());
        assert!(linux.engine.is_given_up());
        assert!(linux.engine.bring_back(Instant::now()));
    }
}

#[tokio::test(start_paused = true)]
async fn hands_claude_desktop_linuxs_own_claude_links_without_coming_forward() {
    let link = |path: &str| format!("claude://claude.ai/new?q={path}");
    let mut linux = Linux::new();
    assert!(
        !linux.engine.guest_link(link("early"), Instant::now()),
        "no window yet"
    );
    linux.open(1);
    for refused in ["https://claude.ai/login", "claude://", "file:///etc/passwd"] {
        assert!(
            !linux.engine.guest_link(refused.to_owned(), Instant::now()),
            "{refused}"
        );
    }
    assert!(linux.engine.guest_link(link("1"), Instant::now()));
    assert_eq!(
        linux.effects(),
        [Effect::Guest(ToGuest::OpenUri { url: link("1") })],
        "neither raised nor focused"
    );
    // Claude Desktop bringing its window up for it only asks for attention.
    linux
        .send(&ToHost::Request {
            id: 1,
            action: WindowAction::Activate,
        })
        .unwrap();
    assert_eq!(linux.effects(), [Effect::Native(1, Native::Attention)]);
    // Linux's links have a limit of their own, and never use up the person's sign-ins.
    assert!(linux.engine.guest_link(link("2"), Instant::now()));
    assert!(linux.engine.guest_link(link("3"), Instant::now()));
    assert!(!linux.engine.guest_link(link("4"), Instant::now()));
    linux.effects();
    let sign_in = "claude://login/google-auth?code=1".to_owned();
    assert!(linux.engine.open_uri(sign_in.clone(), Instant::now()));
    assert_eq!(
        linux.effects(),
        [
            Effect::Guest(ToGuest::OpenUri { url: sign_in }),
            Effect::Raise
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_linked_windows_daemon_cannot_bring_claude_desktop_forward_with_a_sign_in() {
    let link = |code: &str| format!("claude://login/google-auth?code={code}");
    let mut linux = Linux::new();
    linux.engine.intent = Intent::new(true);
    linux.open(1);
    assert!(linux.engine.link(link("1"), false, Instant::now()));
    assert_eq!(
        linux.effects(),
        [Effect::Guest(ToGuest::OpenUri { url: link("1") })]
    );
    linux.send(&window(2, Role::Toplevel, None, 0, 0)).unwrap();
    assert!(linux.effects().contains(&Effect::Native(
        2,
        Native::Create {
            width: 800,
            height: 600,
            focus: false,
            awaited: false
        }
    )));
    // The person finishes signing in there, in this program's own Google Chrome.
    assert!(linux.engine.link(link("2"), true, Instant::now()));
    assert_eq!(
        linux.effects(),
        [
            Effect::Guest(ToGuest::OpenUri { url: link("2") }),
            Effect::Raise
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn hands_linux_only_claude_links_while_it_runs_a_few_a_minute() {
    let link = |path: &str| format!("claude://login/google-auth?code={path}");
    let mut linux = Linux::new();
    assert!(
        !linux.engine.open_uri(link("early"), Instant::now()),
        "no window yet"
    );
    linux.open(1);
    for refused in [
        "https://claude.ai/login",
        "claude://",
        "claude://login\nevil",
        "javascript:alert(1)",
    ] {
        assert!(
            !linux.engine.open_uri(refused.to_owned(), Instant::now()),
            "{refused}"
        );
    }
    assert!(linux.effects().is_empty());
    assert!(linux.engine.open_uri(link("1"), Instant::now()));
    assert_eq!(
        linux.effects(),
        [
            Effect::Guest(ToGuest::OpenUri { url: link("1") }),
            Effect::Raise
        ]
    );
    assert!(linux.engine.open_uri(link("2"), Instant::now()));
    assert!(linux.engine.open_uri(link("3"), Instant::now()));
    linux.effects();
    assert!(
        !linux.engine.open_uri(link("4"), Instant::now()),
        "over the limit"
    );
    assert!(linux.effects().is_empty());
    tokio::time::advance(Duration::from_secs(20)).await;
    assert!(linux.engine.open_uri(link("5"), Instant::now()));
    linux.effects();
    // Coming back from the browser counts as using the session: a window Linux opens now
    // takes the focus.
    linux.send(&window(2, Role::Toplevel, None, 0, 0)).unwrap();
    assert!(linux.effects().contains(&Effect::Native(
        2,
        Native::Create {
            width: 800,
            height: 600,
            focus: true,
            awaited: false
        }
    )));
}

/// The link the daemon hands over for a conversation the person goes on with there.
fn conversation(session: u32) -> String {
    format!("claude://resume?session=0b7c6f2e-8d1a-4c3b-9e5f-{session:012}")
}

#[tokio::test(start_paused = true)]
async fn a_conversation_asked_for_while_the_app_opens_waits_for_its_first_window() {
    let mut linux = Linux::new();
    assert!(linux.engine.open_uri(conversation(1), Instant::now()));
    assert!(linux.engine.open_uri(conversation(2), Instant::now()));
    assert!(
        !linux.engine.guest_link(conversation(3), Instant::now()),
        "a program in Linux waits for nothing"
    );
    assert!(linux.effects().is_empty(), "nothing takes it yet");

    linux.send(&window(1, Role::Toplevel, None, 0, 0)).unwrap();
    let effects = linux.effects();
    assert_eq!(
        effects[1..],
        [
            Effect::Running,
            Effect::Guest(ToGuest::OpenUri {
                url: conversation(2)
            })
        ],
        "the one asked for last"
    );
    linux.send(&window(2, Role::Toplevel, None, 0, 0)).unwrap();
    assert_eq!(linux.guest(), [], "once");
}

#[tokio::test(start_paused = true)]
async fn a_conversation_is_not_handed_over_once_it_waited_too_long_for_a_window() {
    let mut linux = Linux::new();
    assert!(linux.engine.open_uri(conversation(1), Instant::now()));
    tokio::time::advance(Duration::from_secs(31)).await;
    linux.send(&window(1, Role::Toplevel, None, 0, 0)).unwrap();
    let effects = linux.effects();
    assert_eq!(
        effects[1..],
        [Effect::Running],
        "the daemon is about to let go of it: it may go on here"
    );
    // Asked for again, it goes at once.
    assert!(linux.engine.open_uri(conversation(1), Instant::now()));
    assert_eq!(
        linux.guest(),
        [ToGuest::OpenUri {
            url: conversation(1)
        }]
    );
}

#[tokio::test(start_paused = true)]
async fn conversations_never_use_up_the_links_of_a_sign_in() {
    let mut linux = Linux::new();
    linux.open(1);
    for session in 0..10 {
        assert!(linux.engine.open_uri(conversation(session), Instant::now()));
        assert_eq!(
            linux.effects(),
            [
                Effect::Guest(ToGuest::OpenUri {
                    url: conversation(session)
                }),
                Effect::Raise
            ]
        );
    }
    assert!(
        !linux.engine.open_uri(conversation(10), Instant::now()),
        "nobody asks for so many"
    );
    let sign_in = "claude://login/google-auth?code=1".to_owned();
    assert!(linux.engine.open_uri(sign_in, Instant::now()));
    tokio::time::advance(Duration::from_secs(3)).await;
    assert!(linux.engine.open_uri(conversation(10), Instant::now()));
}

#[tokio::test(start_paused = true)]
async fn opens_files_on_this_computer_only_right_after_input_a_few_a_minute() {
    let open = |path: &str| ToHost::OpenPath {
        path: path.to_owned(),
        reveal: false,
    };
    let mut linux = Linux::new();
    linux.open(1);
    linux.send(&open("/Users/me/a.pdf")).unwrap();
    assert!(linux.effects().is_empty(), "nobody asked");
    linux
        .input(
            1,
            json!([{"type": "pointer_button", "id": 1, "button": 272, "pressed": true}]),
        )
        .unwrap();
    linux.effects();
    linux.send(&open("/Users/me/a.pdf")).unwrap();
    assert!(
        linux.effects().is_empty(),
        "no window of the session in front"
    );
    linux.engine.focus(1, true);
    linux.effects();
    for _ in 0..3 {
        linux.send(&open("/Users/me/a.pdf")).unwrap();
        assert_eq!(
            linux.effects(),
            [Effect::OpenPath {
                path: "/Users/me/a.pdf".to_owned(),
                reveal: false
            }]
        );
    }
    linux.send(&open("/Users/me/a.pdf")).unwrap();
    assert!(linux.effects().is_empty(), "over the limit");
    assert!(
        linux.send(&open("relative/a.pdf")).is_err(),
        "a path that is not absolute and clean breaks the protocol"
    );
}

#[tokio::test(start_paused = true)]
async fn shows_files_in_the_file_manager_under_the_same_rules_as_opening_them() {
    let reveal = ToHost::OpenPath {
        path: "/Users/me/報告 1.xlsx".to_owned(),
        reveal: true,
    };
    let mut linux = Linux::new();
    linux.open(1);
    linux.send(&reveal).unwrap();
    assert!(linux.effects().is_empty(), "nobody asked");
    linux.engine.focus(1, true);
    linux
        .input(
            1,
            json!([{"type": "pointer_button", "id": 1, "button": 273, "pressed": true}]),
        )
        .unwrap();
    linux.effects();
    linux.send(&reveal).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::OpenPath {
            path: "/Users/me/報告 1.xlsx".to_owned(),
            reveal: true
        }]
    );
    tokio::time::advance(Duration::from_secs(11)).await;
    linux.send(&reveal).unwrap();
    assert!(
        linux.effects().is_empty(),
        "ten seconds after the right-click, it is no longer the person's"
    );
}
