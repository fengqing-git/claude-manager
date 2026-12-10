use super::*;

const FULL: Switches = Switches {
    can_send: true,
    can_answer: true,
    can_full_access: true,
    can_start_stop: false,
    can_terminal: false,
};

const TERMINAL: Switches = Switches {
    can_terminal: true,
    ..FULL
};

fn terminal(is_on: bool) -> SwitchChange {
    SwitchChange {
        terminal: Some(is_on),
        ..SwitchChange::default()
    }
}

#[test]
fn the_terminal_is_off_on_a_new_phone_and_builds_on_full_access() {
    const { assert!(!Switches::NEW_PHONE.can_terminal) };
    assert!(!FULL.capabilities().contains(PhoneCapability::ChatTerminal));
    assert_eq!(
        Switches::NEW_PHONE.changed(terminal(true)),
        Err(MissingSwitch::FullAccess)
    );
    assert_eq!(
        Switches::BEFORE_KEPT.changed(terminal(true)),
        Err(MissingSwitch::Answer)
    );
    assert_eq!(
        Switches::VIEW_ONLY.changed(terminal(true)),
        Err(MissingSwitch::Send)
    );
    let on = FULL.changed(terminal(true)).unwrap();
    assert_eq!(on, TERMINAL);
    let capabilities = on.capabilities();
    assert!(capabilities.contains(PhoneCapability::ChatTerminal));
    assert!(
        capabilities
            .require(cm_remote::api::Method::PressTerminalKeys.capabilities())
            .is_ok()
    );
    assert_eq!(
        on.raised_from(FULL),
        Raised {
            terminal: true,
            ..Raised::default()
        }
    );
    // Full access and the terminal at once, in one verification.
    let both = SwitchChange {
        full_access: Some(true),
        terminal: Some(true),
        ..SwitchChange::default()
    };
    assert_eq!(Switches::NEW_PHONE.changed(both), Ok(TERMINAL));
    assert_eq!(
        MissingSwitch::FullAccess.to_api().param("needs"),
        Some("canUseFullAccess")
    );
}

#[test]
fn turning_off_what_it_builds_on_turns_the_terminal_off_and_it_alone_leaves_the_rest() {
    for off in [
        SwitchChange {
            full_access: Some(false),
            ..SwitchChange::default()
        },
        SwitchChange {
            answer: Some(false),
            ..SwitchChange::default()
        },
        SwitchChange {
            send: Some(false),
            ..SwitchChange::default()
        },
    ] {
        assert!(!TERMINAL.changed(off).unwrap().can_terminal, "{off:?}");
    }
    assert_eq!(TERMINAL.changed(terminal(false)), Ok(FULL));
    let ungrounded = Switches {
        can_full_access: false,
        ..TERMINAL
    };
    assert!(!ungrounded.grounded().can_terminal);
    assert!(
        !ungrounded
            .grounded()
            .capabilities()
            .contains(PhoneCapability::ChatTerminal)
    );
}

#[test]
fn a_copy_that_claims_the_terminal_is_caught_and_never_wins() {
    let claimed = SwitchCopy {
        can_terminal: true,
        ..FULL.copy()
    };
    let (holds, is_tampered) = FULL.with_copy(claimed);
    assert!(is_tampered && !holds.can_terminal);
    let lower = SwitchCopy {
        can_terminal: false,
        ..TERMINAL.copy()
    };
    assert_eq!(TERMINAL.with_copy(lower), (FULL, false));
    let raised = Raised {
        terminal: true,
        ..Raised::default()
    };
    assert!(raised.is_any());
    assert!(!raised.is_within(Raised::FULL_ACCESS));
    assert!(raised.is_within(raised));
}
