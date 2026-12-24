use super::*;

const MODES: [PermissionModeId; 7] = [
    PermissionModeId::Default,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Plan,
    PermissionModeId::Auto,
    PermissionModeId::Bypass,
    PermissionModeId::DontAsk,
    PermissionModeId::Unknown,
];

fn permission(decision: PermissionDecision, option: Option<u8>) -> CardAnswer {
    CardAnswer::Permission {
        decision,
        option,
        note: None,
    }
}

fn answer(answer: CardAnswer) -> ChatAction {
    ChatAction::Answer {
        card: "c".to_owned(),
        answer,
    }
}

fn send() -> ChatAction {
    ChatAction::Send {
        text: "go on".to_owned(),
        images: Vec::new(),
        when: cm_chat_proto::SendWhen::Queue,
    }
}

fn switch_to(mode: PermissionModeId) -> ChatAction {
    ChatAction::SetMode {
        mode,
        confirm_dangerous: mode == PermissionModeId::Bypass,
    }
}

#[test]
fn only_modes_where_claude_asks_before_running_commands_go_without_full_access() {
    for mode in [
        PermissionModeId::Default,
        PermissionModeId::Plan,
        PermissionModeId::DontAsk,
    ] {
        assert!(!mode_needs_full_access(mode), "{mode:?}");
        assert!(!mode_needs_answer(mode), "{mode:?}");
        assert_eq!(mode_capabilities(Some(mode)), SEND);
    }
    assert!(!mode_needs_full_access(PermissionModeId::AcceptEdits));
    assert!(mode_needs_answer(PermissionModeId::AcceptEdits));
    assert_eq!(
        mode_capabilities(Some(PermissionModeId::AcceptEdits)),
        SEND_AND_ANSWER
    );
    for mode in [
        PermissionModeId::Auto,
        PermissionModeId::Bypass,
        PermissionModeId::Unknown,
    ] {
        assert!(mode_needs_full_access(mode), "{mode:?}");
        assert!(mode_needs_answer(mode), "{mode:?}");
        assert_eq!(
            mode_capabilities(Some(mode)),
            SEND_AND_ANSWER_WITH_FULL_ACCESS
        );
    }
    assert_eq!(mode_capabilities(None), SEND);
}

#[test]
fn an_answer_that_keeps_applying_needs_full_access() {
    assert_eq!(
        answer_capabilities(&permission(PermissionDecision::Allow, None)),
        ANSWER
    );
    assert_eq!(
        answer_capabilities(&permission(PermissionDecision::Deny, None)),
        ANSWER
    );
    for lasting in [
        permission(PermissionDecision::Allow, Some(0)),
        permission(PermissionDecision::AllowSession, None),
        permission(PermissionDecision::Unknown, None),
    ] {
        assert_eq!(
            answer_capabilities(&lasting),
            ANSWER_WITH_FULL_ACCESS,
            "{lasting:?}"
        );
    }
}

/// The chat contract refuses some of these from any viewer; were it to take one, the switch
/// would still be asked for.
#[test]
fn a_plan_approved_into_a_mode_that_needs_full_access_needs_it() {
    let approve = |then| CardAnswer::Plan {
        decision: PlanDecision::Approve { then },
    };
    for mode in MODES {
        let expected = if mode_needs_full_access(mode) {
            ANSWER_WITH_FULL_ACCESS
        } else {
            ANSWER
        };
        assert_eq!(answer_capabilities(&approve(mode)), expected, "{mode:?}");
        assert_eq!(action_capabilities(&answer(approve(mode))), expected);
    }
    assert_eq!(
        answer_capabilities(&approve(PermissionModeId::AcceptEdits)),
        ANSWER
    );
    for unknown in [
        CardAnswer::Plan {
            decision: PlanDecision::Unknown,
        },
        CardAnswer::Unknown,
    ] {
        assert_eq!(answer_capabilities(&unknown), ANSWER_WITH_FULL_ACCESS);
    }
}

#[test]
fn where_claude_runs_commands_without_asking_only_stopping_it_needs_no_more() {
    let granted = PhoneCapabilities::default();
    let send = send();
    let allow = answer(permission(PermissionDecision::Allow, None));
    let deny = answer(permission(PermissionDecision::Deny, None));
    let question = answer(CardAnswer::Question {
        answers: Vec::new(),
        is_skipped: false,
    });
    let calm_down = switch_to(PermissionModeId::Default);
    let edits_only = switch_to(PermissionModeId::AcceptEdits);
    for mode in MODES {
        let dangerous = mode_needs_full_access(mode);
        let refused = Err(ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess,
        });
        for carries_on in [&send, &ChatAction::Retry, &allow, &question] {
            let expected = if dangerous { refused.clone() } else { Ok(()) };
            assert_eq!(
                check_in_mode(carries_on, mode, &granted),
                expected,
                "{mode:?}"
            );
        }
        for settles in [&ChatAction::Stop, &deny, &calm_down, &edits_only] {
            assert_eq!(check_in_mode(settles, mode, &granted), Ok(()), "{mode:?}");
        }
        assert_eq!(
            check_in_mode(&send, mode, &PhoneCapabilities::all()),
            Ok(())
        );
        let expected = if dangerous { refused } else { Ok(()) };
        assert_eq!(check_start_mode(mode, &granted), expected);
    }
}

#[test]
fn accept_edits_needs_only_the_switch_to_send_or_answer() {
    let granted = PhoneCapabilities::default();
    let edits = PermissionModeId::AcceptEdits;
    let approve = answer(CardAnswer::Plan {
        decision: PlanDecision::Approve { then: edits },
    });
    let allow = answer(permission(PermissionDecision::Allow, None));
    for action in [&send(), &switch_to(edits), &approve, &allow] {
        assert_eq!(check_in_mode(action, edits, &granted), Ok(()), "{action:?}");
        assert_eq!(
            check_in_mode(action, PermissionModeId::Default, &granted),
            Ok(())
        );
    }
    assert_eq!(check_start_mode(edits, &granted), Ok(()));
}

/// In `acceptEdits` Claude may rewrite the project's settings and hooks without asking, so a
/// phone that may not answer may not choose it, start in it or keep it going, but may still
/// stop it and take it back to a mode that asks.
#[test]
fn accept_edits_needs_the_switch_to_answer() {
    let edits = PermissionModeId::AcceptEdits;
    let cannot_answer = PhoneCapabilities::default().without(PhoneCapability::Answer);
    let refused = Err(ApiError::NotAllowed {
        capability: PhoneCapability::Answer,
    });
    for action in [&send(), &ChatAction::Retry, &switch_to(edits)] {
        assert_eq!(check_in_mode(action, edits, &cannot_answer), refused);
    }
    assert_eq!(
        check_in_mode(&switch_to(edits), PermissionModeId::Default, &cannot_answer),
        refused
    );
    assert_eq!(check_start_mode(edits, &cannot_answer), refused);
    assert_eq!(action_capabilities(&switch_to(edits)), SEND_AND_ANSWER);
    for settles in [
        ChatAction::Stop,
        switch_to(PermissionModeId::Default),
        switch_to(PermissionModeId::Plan),
    ] {
        assert_eq!(check_in_mode(&settles, edits, &cannot_answer), Ok(()));
    }
    assert_eq!(
        check_in_mode(&send(), PermissionModeId::Default, &cannot_answer),
        Ok(())
    );
    assert_eq!(
        check_in_mode(&send(), edits, &PhoneCapabilities::default()),
        Ok(())
    );
}

#[test]
fn auto_bypass_and_an_unknown_mode_still_need_full_access() {
    let granted = PhoneCapabilities::default();
    let refused = Err(ApiError::NotAllowed {
        capability: PhoneCapability::FullAccess,
    });
    for mode in [
        PermissionModeId::Auto,
        PermissionModeId::Bypass,
        PermissionModeId::Unknown,
    ] {
        let approve = answer(CardAnswer::Plan {
            decision: PlanDecision::Approve { then: mode },
        });
        for action in [&switch_to(mode), &approve] {
            assert_eq!(
                check_in_mode(action, PermissionModeId::Default, &granted),
                refused,
                "{mode:?}"
            );
        }
        assert_eq!(check_in_mode(&send(), mode, &granted), refused, "{mode:?}");
        assert_eq!(check_start_mode(mode, &granted), refused, "{mode:?}");
        let with_full_access = PhoneCapabilities::all();
        assert_eq!(check_in_mode(&send(), mode, &with_full_access), Ok(()));
        assert_eq!(check_start_mode(mode, &with_full_access), Ok(()));
    }
}

/// Where Claude runs commands without asking, no permission request is left to answer: a phone
/// with full access but not the switch to answer may not choose such a mode, start in it, keep it
/// going with a message or approve a plan into it, but may still stop it, refuse a card and take
/// it back to a mode that asks. One without either switch is told of the switch to answer first.
#[test]
fn auto_bypass_and_an_unknown_mode_need_the_switch_to_answer_too() {
    let full_only = PhoneCapabilities::all().without(PhoneCapability::Answer);
    let neither = full_only.clone().without(PhoneCapability::FullAccess);
    let refused = Err(ApiError::NotAllowed {
        capability: PhoneCapability::Answer,
    });
    let deny = answer(permission(PermissionDecision::Deny, None));
    for mode in [
        PermissionModeId::Auto,
        PermissionModeId::Bypass,
        PermissionModeId::Unknown,
    ] {
        let approve = answer(CardAnswer::Plan {
            decision: PlanDecision::Approve { then: mode },
        });
        for granted in [&full_only, &neither] {
            for action in [&switch_to(mode), &approve] {
                assert_eq!(
                    check_in_mode(action, PermissionModeId::Default, granted),
                    refused,
                    "{mode:?} {action:?}"
                );
            }
            assert_eq!(check_in_mode(&send(), mode, granted), refused, "{mode:?}");
            assert_eq!(check_in_mode(&deny, mode, granted), refused, "{mode:?}");
            assert_eq!(check_start_mode(mode, granted), refused, "{mode:?}");
            for settles in [ChatAction::Stop, switch_to(PermissionModeId::Default)] {
                assert_eq!(check_in_mode(&settles, mode, granted), Ok(()), "{mode:?}");
            }
        }
        assert_eq!(
            capabilities_in_mode(&send(), mode),
            SEND_AND_ANSWER_WITH_FULL_ACCESS
        );
        assert_eq!(
            check_in_mode(&send(), mode, &PhoneCapabilities::all()),
            Ok(())
        );
        assert_eq!(check_start_mode(mode, &PhoneCapabilities::all()), Ok(()));
    }
}

/// Whatever a conversation's mode and whatever is asked of it, a phone that may not view is
/// refused for that first.
#[test]
fn every_action_and_every_answer_needs_view() {
    let blind = PhoneCapabilities::all().without(PhoneCapability::View);
    let refused = Err(ApiError::NotAllowed {
        capability: PhoneCapability::View,
    });
    let actions = [
        send(),
        ChatAction::Stop,
        ChatAction::Retry,
        ChatAction::SetModel {
            model: "opus".to_owned(),
        },
        ChatAction::Unqueue {
            entry: "q1".to_owned(),
            is_back_to_box: false,
        },
        switch_to(PermissionModeId::AcceptEdits),
        switch_to(PermissionModeId::Bypass),
        answer(permission(PermissionDecision::Allow, None)),
        answer(permission(PermissionDecision::Deny, None)),
        answer(permission(PermissionDecision::Allow, Some(0))),
        answer(permission(PermissionDecision::AllowSession, None)),
        answer(CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: false,
        }),
        answer(CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning {
                note: String::new(),
            },
        }),
    ];
    for mode in MODES {
        for action in &actions {
            assert!(
                capabilities_in_mode(action, mode).contains(&PhoneCapability::View),
                "{action:?} in {mode:?}"
            );
            assert_eq!(check_in_mode(action, mode, &blind), refused, "{action:?}");
        }
        assert_eq!(check_start_mode(mode, &blind), refused, "{mode:?}");
    }
}

#[test]
fn a_conversation_goes_on_in_its_last_mode_only_where_the_phone_may_start_in_it() {
    use PermissionModeId::{AcceptEdits, Auto, Bypass, Default, DontAsk, Plan, Unknown};
    use PhoneCapability::{Answer, FullAccess, Send, View};
    let sends = PhoneCapabilities::of(&[View, Send]);
    let answers = PhoneCapabilities::of(&[View, Send, Answer]);
    let full = PhoneCapabilities::of(&[View, Send, Answer, FullAccess]);
    assert_eq!(resume_mode(Some(Plan), &sends, false), Plan);
    assert_eq!(resume_mode(Some(DontAsk), &sends, false), DontAsk);
    assert_eq!(resume_mode(Some(AcceptEdits), &answers, false), AcceptEdits);
    assert_eq!(
        resume_mode(Some(AcceptEdits), &sends, false),
        Default,
        "without the switch to answer"
    );
    assert_eq!(resume_mode(Some(Auto), &answers, false), Default);
    assert_eq!(resume_mode(Some(Auto), &full, false), Auto);
    assert_eq!(
        resume_mode(Some(Bypass), &full, false),
        Default,
        "full access only once the person said so on the phone"
    );
    assert_eq!(resume_mode(Some(Bypass), &full, true), Bypass);
    assert_eq!(resume_mode(Some(Bypass), &answers, true), Default);
    for unknown in [None, Some(Unknown)] {
        assert_eq!(resume_mode(unknown, &full, true), Default, "{unknown:?}");
    }
}

#[test]
fn moving_a_card_to_the_terminal_needs_the_terminal_in_every_mode() {
    let to_terminal = answer(CardAnswer::Terminal);
    assert_eq!(action_capabilities(&to_terminal), CHAT_TERMINAL);
    let full_access = PhoneCapabilities::all().without(PhoneCapability::ChatTerminal);
    for mode in MODES {
        assert_eq!(
            capabilities_in_mode(&to_terminal, mode),
            CHAT_TERMINAL,
            "{mode:?}"
        );
        assert_eq!(
            check_in_mode(&to_terminal, mode, &full_access),
            Err(ApiError::NotAllowed {
                capability: PhoneCapability::ChatTerminal
            }),
            "{mode:?}"
        );
        assert_eq!(
            check_in_mode(&to_terminal, mode, &PhoneCapabilities::all()),
            Ok(())
        );
    }
}
