//! What a phone of the second contract version may do in a conversation (`remote.md`, 第二期
//! 契約, P2), as the computer checks it when the work runs: slash commands, the effort, sending
//! again, dropping a waiting message, skipping a card whole, and what the session was given.

use cm_chat_proto::{
    Capability, CardState, ChatRef, InstanceId, Question, QuestionOption, SendWhen,
};
use cm_remote::api::{Granted, PhoneCapability};

use super::super::chats::{QueuedWhole, WaitingCard};
use super::super::given::TERMINAL_MENU;
use super::super::slash;
use super::*;
use crate::remote::testing::chats::live;

fn full() -> PhoneCapabilities {
    PhoneCapabilities::default().with(PhoneCapability::FullAccess)
}

fn command(action: ChatAction) -> ChatCommand {
    ChatCommand {
        chat: ChatRef {
            instance: InstanceId::from(uuid::Uuid::nil()),
            session: "33333333-2222-4333-8444-555555555555".to_owned(),
        },
        key: "k1".to_owned(),
        action,
        viewer: None,
    }
}

fn send(text: &str) -> ChatAction {
    ChatAction::Send {
        text: text.to_owned(),
        images: Vec::new(),
        when: SendWhen::Queue,
    }
}

fn terminal_menu() -> Result<(), ApiError> {
    Err(unsupported(TERMINAL_MENU))
}

fn check(
    capabilities: &PhoneCapabilities,
    state: &ChatState,
    action: ChatAction,
) -> Result<(), ApiError> {
    check_command(capabilities, Some(state), None, None, &command(action))
}

/// Everything a session of the second contract version may be given.
fn all_given() -> Granted {
    Granted::new(Capability::PHONE, Capability::PHONE, &[], &[])
}

#[test]
fn every_screen_of_the_terminal_is_refused_and_every_other_command_goes() {
    let state = live(PermissionModeId::Default);
    let screens = slash::terminal_screens();
    assert_eq!(screens.len(), 42);
    for screen in &screens {
        for text in [
            format!("/{screen}"),
            format!("/{screen} with words"),
            format!("  /{}", screen.to_uppercase()),
        ] {
            assert_eq!(
                check(&full(), &state, send(&text)),
                terminal_menu(),
                "{text}"
            );
            assert_eq!(check_slash(&text), terminal_menu(), "{text}");
        }
    }
    for text in ["/export", "/goal ", "/FAST", "/usage week"] {
        assert_eq!(
            check(&full(), &state, send(text)),
            terminal_menu(),
            "{text}"
        );
        assert_eq!(check_slash(text), terminal_menu(), "{text}");
    }
    for text in [
        "/export notes.md",
        "/goal ship it",
        "/fast on",
        "/compact keep the plan",
        "/review",
        "/clear",
        "/context",
        "/usage",
        "/effort high",
        "/model opus",
        "/some-skill",
    ] {
        assert_eq!(check(&full(), &state, send(text)), Ok(()), "{text}");
        assert_eq!(check_slash(text), Ok(()), "{text}");
    }
    assert_eq!(check_slash("fix the /config page"), Ok(()));
}

#[test]
fn a_slash_command_needs_all_four_switches_wherever_the_conversation_stands() {
    for mode in [PermissionModeId::Default, PermissionModeId::Plan] {
        let state = live(mode);
        assert_eq!(
            check(&PhoneCapabilities::default(), &state, send("/compact")),
            Err(ApiError::NotAllowed {
                capability: PhoneCapability::FullAccess
            }),
            "{mode:?}"
        );
        assert_eq!(
            check(&PhoneCapabilities::default(), &state, send("go on")),
            Ok(())
        );
    }
}

#[test]
fn the_effort_is_one_the_conversation_offers_and_needs_full_access() {
    let mut state = live(PermissionModeId::Default);
    state.controls.efforts = vec!["low".to_owned(), "high".to_owned()];
    let effort = |level: &str| ChatAction::SetEffort {
        level: level.to_owned(),
    };
    assert_eq!(check(&full(), &state, effort("high")), Ok(()));
    assert_eq!(
        check(&full(), &state, effort("max")),
        Err(unsupported("effort"))
    );
    assert_eq!(
        check(&PhoneCapabilities::default(), &state, effort("high")),
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess
        })
    );
    assert!(check_command(&full(), None, None, None, &command(effort("high"))).is_err());
}

#[test]
fn sending_again_and_dropping_a_waiting_message_need_the_switch_to_send_and_the_message() {
    let mut state = live(PermissionModeId::Default);
    state.queued = vec![QueuedWhole {
        id: "q1".to_owned(),
        text: "later".to_owned(),
        images: Vec::new(),
    }];
    let sends = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::Send]);
    let drop_it = |entry: &str| ChatAction::Unqueue {
        entry: entry.to_owned(),
        is_back_to_box: false,
    };
    assert_eq!(check(&sends, &state, ChatAction::Retry), Ok(()));
    assert_eq!(check(&sends, &state, drop_it("q1")), Ok(()));
    assert_eq!(
        check(&sends, &state, drop_it("q9")),
        Err(ApiError::NotFound {
            what: Missing::Item
        })
    );
    let viewer = PhoneCapabilities::of(&[PhoneCapability::View]);
    for action in [ChatAction::Retry, drop_it("q1")] {
        assert_eq!(
            check(&viewer, &state, action),
            Err(ApiError::NotAllowed {
                capability: PhoneCapability::Send
            })
        );
    }
    // Where Claude acts without asking, keeping it going needs full access.
    let bypass = live(PermissionModeId::Bypass);
    assert!(check(&sends, &bypass, ChatAction::Retry).is_err());
    assert!(check_command(&sends, None, None, None, &command(ChatAction::Retry)).is_err());
}

#[test]
fn a_question_card_is_skipped_whole_with_the_switch_to_answer() {
    let mut state = live(PermissionModeId::Default);
    state.cards = vec![WaitingCard {
        id: "request-3".to_owned(),
        card: Card {
            ask: CardAsk::Question {
                questions: vec![Question {
                    text: "Which one?".to_owned(),
                    header: None,
                    options: ["A", "B"]
                        .into_iter()
                        .map(|label| QuestionOption {
                            label: label.to_owned(),
                            description: None,
                        })
                        .collect(),
                    is_multi: false,
                }],
            },
            state: CardState::Pending,
        },
        since: None,
    }];
    let skip = ChatAction::Answer {
        card: "request-3".to_owned(),
        answer: CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: true,
        },
    };
    let answers = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::Answer]);
    assert_eq!(check(&answers, &state, skip.clone()), Ok(()));
    let sends = PhoneCapabilities::of(&[PhoneCapability::View, PhoneCapability::Send]);
    assert_eq!(
        check(&sends, &state, skip),
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::Answer
        })
    );
}

#[test]
fn what_the_session_was_not_given_is_refused_as_the_work_runs() {
    let skip = ChatAction::Answer {
        card: "c".to_owned(),
        answer: CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: true,
        },
    };
    let cases = [
        (send("/compact"), "slashCommands"),
        (
            ChatAction::SetEffort {
                level: "high".to_owned(),
            },
            "setEffort",
        ),
        (ChatAction::Retry, "retry"),
        (
            ChatAction::Unqueue {
                entry: "q1".to_owned(),
                is_back_to_box: false,
            },
            "unqueueDrop",
        ),
        (skip, "skipQuestions"),
        (
            ChatAction::Answer {
                card: "c".to_owned(),
                answer: CardAnswer::SubSession { is_started: false },
            },
            "subSession",
        ),
    ];
    for (action, word) in cases {
        assert_eq!(
            check_given(&Granted::none(), &action),
            Err(unsupported(word)),
            "{word}"
        );
        assert_eq!(check_given(&all_given(), &action), Ok(()), "{word}");
    }
    for action in [
        send("go on"),
        ChatAction::Stop,
        ChatAction::Unqueue {
            entry: "q1".to_owned(),
            is_back_to_box: true,
        },
    ] {
        assert_eq!(check_given(&Granted::none(), &action), Ok(()));
    }
}

#[test]
fn what_a_phone_does_is_recorded_by_its_own_code() {
    assert_eq!(
        Action::of_command(&send("/compact")).map(Action::code),
        Some("slashCommand")
    );
    assert_eq!(
        Action::of_command(&ChatAction::Retry).map(Action::code),
        Some("send")
    );
    assert_eq!(
        Action::of_command(&ChatAction::SetEffort {
            level: "high".to_owned()
        })
        .map(Action::code),
        Some("setEffort")
    );
    for (action, code) in [
        (Action::Setting, "setting"),
        (Action::StopTask, "stopTask"),
        (Action::Branch, "branch"),
        (Action::EndChat, "endChat"),
        (Action::Worktree, "worktree"),
    ] {
        assert_eq!(action.code(), code);
    }
}
