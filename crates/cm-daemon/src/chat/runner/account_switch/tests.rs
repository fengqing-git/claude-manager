use cm_chat_screen::account_dialog::{AccountOption, ConfirmOption};

use super::*;

const ACME: Uuid = Uuid::from_u128(0x1111_1111_1111_4111_8111_1111_1111_1111);
const BOB: &str = "bob@example.com (Acme)";
const SESSION: &str = "11111111-2222-4333-8444-555555555555";

fn resumed(answers: bool) -> AccountSwitch {
    let start = LaunchStart::Resume {
        session: SESSION.to_owned(),
    };
    AccountSwitch::for_start(&start, answers).unwrap()
}

fn choose(cursor: usize) -> Option<Seen> {
    Some(Seen {
        dialog: Some(AccountDialog::Choose(ChooseScreen {
            started_as: Some("alice@example.com (Acme)".to_owned()),
            signed_in_as: Some(BOB.to_owned()),
            options: vec![
                AccountOption::Exit,
                AccountOption::ChangeLogin,
                AccountOption::Copy(BOB.to_owned()),
            ],
            cursor: Some(cursor),
            is_recorded: true,
        })),
        is_shown: true,
    })
}

/// 2.1.353's first screen, read from its strings only.
fn choose_353() -> Option<Seen> {
    Some(Seen {
        dialog: Some(AccountDialog::Choose(ChooseScreen {
            started_as: Some("alice@example.com (Acme)".to_owned()),
            signed_in_as: Some(BOB.to_owned()),
            options: vec![
                AccountOption::Exit,
                AccountOption::ChangeLogin,
                AccountOption::DontAskAgain("alice@example.com (Acme)".to_owned()),
                AccountOption::Copy(BOB.to_owned()),
            ],
            cursor: Some(0),
            is_recorded: false,
        })),
        is_shown: true,
    })
}

/// The title, in a dialog drawn some way the app does not know.
fn title_only() -> Option<Seen> {
    Some(Seen {
        dialog: None,
        is_shown: true,
    })
}

fn confirm(cursor: Option<usize>) -> Option<Seen> {
    Some(Seen {
        dialog: Some(AccountDialog::Confirm(ConfirmScreen {
            account: BOB.to_owned(),
            options: vec![ConfirmOption::Continue, ConfirmOption::GoBack],
            cursor,
            is_recorded: true,
        })),
        is_shown: false,
    })
}

fn gone() -> Option<Seen> {
    Some(Seen {
        dialog: None,
        is_shown: false,
    })
}

fn answered(standing: Standing) -> oneshot::Receiver<Standing> {
    let (sender, answer) = oneshot::channel();
    sender.send(standing).unwrap();
    answer
}

/// Steps through looks `ms` milliseconds apart, the screen quiet since long before.
struct Looks {
    switch: AccountSwitch,
    start: Instant,
    at: Duration,
}

impl Looks {
    fn new() -> Self {
        Self::answering(true)
    }

    fn answering(answers: bool) -> Self {
        Self {
            switch: resumed(answers),
            start: Instant::now(),
            at: Duration::from_secs(1),
        }
    }

    fn look(&mut self, seen: Option<Seen>, agreed: bool) -> Action {
        self.at += Duration::from_millis(500);
        let now = self.start + self.at;
        self.switch
            .next(seen, Some(self.start), now, |organization| {
                agreed && organization == ACME
            })
    }

    fn after(&mut self, wait: Duration) {
        self.at += wait;
    }

    fn reason(&self) -> Option<AccountDialogReason> {
        self.switch.shown().map(|shown| shown.reason)
    }
}

#[test]
fn copies_where_agreed_reading_the_screen_before_each_key() {
    let mut looks = Looks::new();
    assert_eq!(looks.look(choose(0), true), Action::Ask);
    looks
        .switch
        .asked(answered(Standing::Agreed { organization: ACME }));
    assert_eq!(
        looks.look(choose(0), true),
        Action::Press(vec![TrustKey::Down, TrustKey::Down])
    );
    assert_eq!(looks.look(choose(1), true), Action::Wait);
    assert_eq!(
        looks.look(choose(2), true),
        Action::Press(vec![TrustKey::Enter])
    );
    // The second screen takes no keys for a moment.
    assert_eq!(looks.look(confirm(None), true), Action::Wait);
    assert_eq!(
        looks.look(confirm(Some(1)), true),
        Action::Press(vec![TrustKey::Up])
    );
    assert_eq!(
        looks.look(confirm(Some(0)), true),
        Action::Press(vec![TrustKey::Enter])
    );
    assert!(!looks.switch.is_behind());
    assert_eq!(looks.look(gone(), true), Action::Wait);
    assert!(looks.switch.has_appeared() && looks.switch.is_behind());
    assert_eq!(looks.switch.shown(), None);
    assert_eq!(looks.switch.due(Some(looks.start + looks.at)), None);
}

#[test]
fn with_answering_off_it_says_what_happened_for_every_form_and_presses_nothing() {
    for seen in [choose(0), choose_353(), title_only()] {
        let mut looks = Looks::answering(false);
        assert!(!looks.switch.is_behind(), "it did not show yet");
        assert_eq!(looks.look(seen, true), Action::Wait);
        assert_eq!(looks.reason(), Some(AccountDialogReason::Unknown));
        assert!(looks.switch.has_appeared());
        for seen in [choose(2), confirm(Some(0))] {
            assert_eq!(looks.look(seen, true), Action::Wait);
            assert!(!looks.switch.is_behind());
        }
        assert_eq!(looks.look(gone(), true), Action::Wait);
        assert_eq!(looks.switch.shown(), None);
        assert!(looks.switch.is_behind(), "the person answered it");
    }
}

#[test]
fn only_a_form_seen_on_a_real_claude_code_is_answered() {
    let mut looks = Looks::new();
    assert_eq!(looks.look(choose_353(), true), Action::Ask);
    looks
        .switch
        .asked(answered(Standing::Agreed { organization: ACME }));
    assert_eq!(looks.look(choose_353(), true), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::Stopped));
}

#[test]
fn accounts_of_different_organizations_are_never_answered() {
    let mut looks = Looks::new();
    assert_eq!(looks.look(choose(0), true), Action::Ask);
    looks.switch.asked(answered(Standing::OtherOrganization));
    assert_eq!(looks.look(choose(0), true), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::OtherOrganization));
    for seen in [choose(0), choose(2), confirm(Some(1)), confirm(Some(0))] {
        assert_eq!(looks.look(seen, true), Action::Wait);
    }
    let shown = looks.switch.shown().unwrap();
    assert_eq!(
        shown.started_as.as_deref(),
        Some("alice@example.com (Acme)")
    );
    assert_eq!(shown.signed_in_as.as_deref(), Some(BOB));
    assert_eq!(shown.organization, None);
}

#[test]
fn without_consent_it_says_where_to_agree_and_presses_nothing() {
    let mut looks = Looks::new();
    looks.look(choose(0), false);
    looks
        .switch
        .asked(answered(Standing::NotAgreed { organization: ACME }));
    assert_eq!(looks.look(choose(0), false), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::NotAgreed));
    assert_eq!(looks.switch.shown().unwrap().organization, Some(ACME));
}

#[test]
fn a_consent_taken_back_stops_it_before_the_next_key() {
    let mut looks = Looks::new();
    looks.look(choose(0), true);
    looks
        .switch
        .asked(answered(Standing::Agreed { organization: ACME }));
    // Taken back between the daemon's answer and the first key.
    assert_eq!(looks.look(choose(0), false), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::NotAgreed));

    let mut looks = Looks::new();
    looks.look(choose(0), true);
    looks
        .switch
        .asked(answered(Standing::Agreed { organization: ACME }));
    looks.look(choose(0), true);
    // Taken back while the cursor moved: no Enter.
    assert_eq!(looks.look(choose(2), false), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::NotAgreed));
}

#[test]
fn a_screen_it_does_not_know_is_left_to_the_person() {
    let mut looks = Looks::new();
    let unknown = Some(Seen {
        dialog: None,
        is_shown: true,
    });
    assert_eq!(looks.look(unknown, true), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::Unknown));

    let mut looks = Looks::new();
    looks.look(choose(0), true);
    looks
        .switch
        .asked(answered(Standing::Agreed { organization: ACME }));
    looks.look(choose(0), true);
    // Something else than the copy came up after the keys.
    assert_eq!(looks.look(confirm(Some(1)), true), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::Stopped));
}

#[test]
fn steps_that_do_not_come_in_time_are_left_to_the_person() {
    // The cursor never gets to the copy.
    let mut looks = Looks::new();
    looks.look(choose(0), true);
    looks
        .switch
        .asked(answered(Standing::Agreed { organization: ACME }));
    looks.look(choose(0), true);
    looks.after(KEY_WAIT);
    assert_eq!(looks.look(choose(0), true), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::Stopped));

    // The second screen never takes keys.
    let mut looks = Looks::new();
    looks.look(choose(2), true);
    looks
        .switch
        .asked(answered(Standing::Agreed { organization: ACME }));
    assert_eq!(
        looks.look(choose(2), true),
        Action::Press(vec![TrustKey::Enter])
    );
    looks.after(ARM_WAIT);
    assert_eq!(looks.look(confirm(None), true), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::Stopped));

    // The daemon never says whose the conversation is.
    let (_sender, answer) = oneshot::channel();
    let mut looks = Looks::new();
    looks.look(choose(0), true);
    looks.switch.asked(answer);
    assert_eq!(looks.look(choose(0), true), Action::Wait);
    assert_eq!(looks.reason(), None);
    looks.after(ASK_WAIT);
    assert_eq!(looks.look(choose(0), true), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::Unknown));

    // The screen cannot be read while a key is awaited.
    let mut looks = Looks::new();
    looks.look(choose(0), true);
    looks
        .switch
        .asked(answered(Standing::Agreed { organization: ACME }));
    looks.look(choose(0), true);
    looks.after(KEY_WAIT);
    assert_eq!(looks.look(None, true), Action::Wait);
    assert_eq!(looks.reason(), Some(AccountDialogReason::Stopped));
}

#[test]
fn the_notice_goes_once_the_person_answered() {
    let mut looks = Looks::new();
    looks.look(choose(0), true);
    looks.switch.asked(answered(Standing::Unknown));
    looks.look(choose(0), true);
    assert_eq!(looks.reason(), Some(AccountDialogReason::Unknown));
    assert_eq!(looks.look(gone(), true), Action::Wait);
    assert_eq!(looks.switch.shown(), None);
}

#[test]
fn only_a_resumed_conversation_is_watched_and_only_until_it_gets_going() {
    let session = SESSION.to_owned();
    let new = LaunchStart::New {
        session: session.clone(),
    };
    assert!(AccountSwitch::for_start(&new, true).is_none());
    assert!(AccountSwitch::for_start(&LaunchStart::Fork { session }, true).is_none());
    let mut switch = resumed(true);
    let start = Instant::now();
    assert_eq!(switch.due(None), None);
    assert_eq!(switch.due(Some(start)), Some(start + QUIET));
    switch.settled();
    assert_eq!(switch.due(Some(start)), None);
}

#[test]
fn reads_the_screen_once_it_is_quiet() {
    let mut switch = resumed(true);
    let printed = Instant::now();
    assert_eq!(
        switch.next(choose(0), Some(printed), printed + QUIET / 2, |_| true),
        Action::Wait
    );
    assert_eq!(switch.due(Some(printed)), Some(printed + QUIET));
    assert_eq!(
        switch.next(choose(0), Some(printed), printed + QUIET, |_| true),
        Action::Ask
    );
}
