use super::*;

const EVERYTHING: Switches = Switches {
    can_send: true,
    can_answer: true,
    can_full_access: true,
    can_start_stop: true,
    can_terminal: false,
};

#[test]
fn starting_and_stopping_is_off_on_a_new_phone_and_builds_on_sending_alone() {
    const { assert!(!Switches::NEW_PHONE.can_start_stop) };
    assert!(
        !Switches::NEW_PHONE
            .capabilities()
            .contains(PhoneCapability::StartStop)
    );
    let start_stop = SwitchChange {
        start_stop: Some(true),
        ..SwitchChange::default()
    };
    assert_eq!(
        Switches::VIEW_ONLY.changed(start_stop),
        Err(MissingSwitch::Send)
    );
    let sending_only = Switches {
        can_answer: false,
        ..Switches::NEW_PHONE
    };
    let on = sending_only.changed(start_stop).unwrap();
    assert!(on.can_start_stop && !on.can_answer, "it needs no answering");
    assert!(on.capabilities().contains(PhoneCapability::StartStop));
    assert_eq!(
        on.raised_from(sending_only),
        Raised {
            start_stop: true,
            ..Raised::default()
        }
    );
}

#[test]
fn turning_sending_off_turns_starting_and_stopping_off_and_answering_does_not() {
    let send_off = SwitchChange {
        send: Some(false),
        ..SwitchChange::default()
    };
    assert_eq!(EVERYTHING.changed(send_off), Ok(Switches::VIEW_ONLY));
    let answer_off = SwitchChange {
        answer: Some(false),
        ..SwitchChange::default()
    };
    let after = EVERYTHING.changed(answer_off).unwrap();
    assert!(after.can_start_stop && !after.can_full_access);
    let blind = Switches {
        can_send: false,
        ..EVERYTHING
    };
    assert!(!blind.grounded().can_start_stop);
}

#[test]
fn a_copy_that_claims_the_switch_is_caught() {
    let kept = Switches::NEW_PHONE;
    let claimed = SwitchCopy {
        can_start_stop: true,
        ..kept.copy()
    };
    let (holds, is_tampered) = kept.with_copy(claimed);
    assert!(is_tampered && !holds.can_start_stop);
    let lower = SwitchCopy {
        can_start_stop: false,
        ..EVERYTHING.copy()
    };
    assert_eq!(
        EVERYTHING.with_copy(lower),
        (
            Switches {
                can_start_stop: false,
                ..EVERYTHING
            },
            false
        )
    );
    assert!(
        Raised {
            start_stop: true,
            ..Raised::default()
        }
        .is_any()
    );
    assert!(
        !Raised {
            start_stop: true,
            ..Raised::default()
        }
        .is_within(Raised::FULL_ACCESS)
    );
}
