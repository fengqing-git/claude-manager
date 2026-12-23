use super::*;
use crate::Screen;

const RULE: &str =
    "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔";

/// The conversation above the dialog, as 2.1.330 draws it at 80 columns.
fn conversation() -> Vec<String> {
    [
        "",
        " ▐▛███▛█   Claude Code v2.1.330",
        "▝▜██████▀  Opus 5.5 · Claude Team",
        " ▝▝   ▝▝   /home/user/project",
        "",
        "",
        "❯ hello there",
        "",
        "● Hello! What would you like to work on?",
        "",
    ]
    .map(str::to_owned)
    .to_vec()
}

fn screen(dialog: &[&str]) -> String {
    let mut rows = conversation();
    rows.push(RULE.to_owned());
    rows.extend(dialog.iter().map(|row| (*row).to_owned()));
    rows.join("\n")
}

/// 2.1.330's first screen at 80 columns, recorded, with the cursor on option `cursor`.
fn choose_330(cursor: usize) -> String {
    let options = [
        "Exit Claude Code",
        "Change login",
        "Copy to bob@example.com (Acme) and continue",
    ];
    let mut rows = vec![
        "  This session belongs to another account".to_owned(),
        String::new(),
        "  Started as    alice@example.com (Acme)".to_owned(),
        "  Logged in as  bob@example.com (Acme)".to_owned(),
        String::new(),
    ];
    for (index, option) in options.iter().enumerate() {
        let mark = if index == cursor { "❯" } else { " " };
        rows.push(format!("  {mark} {option}"));
    }
    rows.extend([
        String::new(),
        String::new(),
        "  Enter to confirm · Esc to exit".to_owned(),
    ]);
    screen(&rows.iter().map(String::as_str).collect::<Vec<_>>())
}

/// 2.1.330's second screen at 52 columns, recorded: no cursor until it takes keys.
fn confirm_330(cursor: Option<usize>) -> String {
    let mark = |index| if cursor == Some(index) { "❯" } else { " " };
    let continue_row = format!("  {} Continue", mark(0));
    let back_row = format!("  {} Go Back", mark(1));
    screen(&[
        "  Copy this session to bob@example.com (Acme)?",
        "",
        "  Continuing this conversation in a new account",
        "  shares its history, including the files that",
        "  Claude read, with that account.",
        "",
        &continue_row,
        &back_row,
        "",
        "",
        "  Enter to confirm · Esc to cancel",
    ])
}

fn chosen(screen: &str) -> ChooseScreen {
    match account_dialog(screen) {
        Some(AccountDialog::Choose(choose)) => choose,
        other => panic!("not the first screen: {other:?}\n{screen}"),
    }
}

fn confirming(screen: &str) -> ConfirmScreen {
    match account_dialog(screen) {
        Some(AccountDialog::Confirm(confirm)) => confirm,
        other => panic!("not the second screen: {other:?}\n{screen}"),
    }
}

#[test]
fn reads_2_1_330s_first_screen_with_the_cursor_on_exit() {
    let choose = chosen(&choose_330(0));
    assert_eq!(
        choose.started_as.as_deref(),
        Some("alice@example.com (Acme)")
    );
    assert_eq!(
        choose.signed_in_as.as_deref(),
        Some("bob@example.com (Acme)")
    );
    assert_eq!(
        choose.options,
        [
            AccountOption::Exit,
            AccountOption::ChangeLogin,
            AccountOption::Copy("bob@example.com (Acme)".to_owned()),
        ]
    );
    assert_eq!(choose.cursor, Some(0));
    assert_eq!(choose.copy(), Some(2));
    assert_eq!(choose.copy_account(), Some("bob@example.com (Acme)"));
    assert_eq!(choose.moves_to_copy(), Some(vec![ARROW_DOWN, ARROW_DOWN]));
    assert!(choose.is_recorded);
}

#[test]
fn needs_no_key_once_the_cursor_is_on_the_copy() {
    assert_eq!(chosen(&choose_330(2)).moves_to_copy(), Some(vec![]));
}

#[test]
fn waits_for_the_second_screen_to_take_keys_then_moves_up_to_continue() {
    let unarmed = confirming(&confirm_330(None));
    assert_eq!(unarmed.account, "bob@example.com (Acme)");
    assert_eq!(
        unarmed.options,
        [ConfirmOption::Continue, ConfirmOption::GoBack]
    );
    assert_eq!(unarmed.moves_to_continue(), None);
    assert!(!unarmed.is_on_continue());
    let armed = confirming(&confirm_330(Some(1)));
    assert_eq!(armed.moves_to_continue(), Some(vec![ARROW_UP]));
    assert!(unarmed.is_recorded && armed.is_recorded);
    assert!(confirming(&confirm_330(Some(0))).is_on_continue());
}

#[test]
fn reads_the_second_screen_unwrapped_at_80_columns() {
    let text = screen(&[
        "  Copy this session to bob@example.com (Acme)?",
        "",
        "  Continuing this conversation in a new account shares its history, including",
        "  the files that Claude read, with that account.",
        "",
        "    Continue",
        "  ❯ Go Back",
        "",
        "",
        "  Enter to confirm · Esc to cancel",
    ]);
    assert_eq!(confirming(&text).cursor, Some(1));
}

/// 2.1.330 at 60 columns with long names, recorded: labels and options alone on their rows, the
/// names cut at 80 characters.
#[test]
fn joins_what_a_narrow_terminal_wrapped() {
    let text = screen(&[
        "  This session belongs to another account",
        "",
        "  Started as",
        "  alice.with.a.rather.long.address@company.example.com",
        "  (Acme Corporation Internat…",
        "  Logged in as",
        "  bob.with.a.rather.long.address@company.example.com (Acme",
        "  Corporation Internatio…",
        "",
        "  ❯ Exit Claude Code",
        "    Change login",
        "    Copy to",
        "    bob.with.a.rather.long.address@company.example.com",
        "    (Acme Corporation Internatio… and continue",
        "",
        "",
        "  Enter to confirm · Esc to exit",
    ]);
    let choose = chosen(&text);
    assert_eq!(
        choose.started_as.as_deref(),
        Some("alice.with.a.rather.long.address@company.example.com (Acme Corporation Internat…")
    );
    assert_eq!(choose.copy(), Some(2));
    assert_eq!(choose.moves_to_copy(), Some(vec![ARROW_DOWN, ARROW_DOWN]));
    let confirm = screen(&[
        "  Copy this session to",
        "  bob.with.a.rather.long.address@company.example.com (Acme",
        "  Corporation Internatio…?",
        "",
        "  Continuing this conversation in a new account shares its",
        "  history, including the files that Claude read, with",
        "  that account.",
        "",
        "    Continue",
        "  ❯ Go Back",
        "",
        "",
        "  Enter to confirm · Esc to cancel",
    ]);
    let confirm = confirming(&confirm);
    assert_eq!(
        squeezed(&confirm.account),
        squeezed(choose.copy_account().unwrap())
    );
    assert_eq!(confirm.moves_to_continue(), Some(vec![ARROW_UP]));
}

#[test]
fn reads_2_1_353s_wording_and_never_counts_dont_ask_again_as_the_copy() {
    let text = screen(&[
        "  This session belongs to another account",
        "",
        "  Started as    alice@example.com (Acme)",
        "  Using         bob@example.com (Acme)",
        "",
        "  ❯ Exit Claude Code",
        "    Change login",
        "    Continue, and don't ask again for alice@example.com (Acme)",
        "    Copy to bob@example.com (Acme) and continue",
        "",
        "  Enter to confirm · Esc to exit",
    ]);
    let choose = chosen(&text);
    assert_eq!(
        choose.options[2],
        AccountOption::DontAskAgain("alice@example.com (Acme)".to_owned())
    );
    assert_eq!(choose.copy(), Some(3));
    assert_eq!(choose.moves_to_copy(), Some(vec![ARROW_DOWN; 3]));
    assert!(!choose.is_recorded);
    assert!(is_shown(&text));
    let confirm = screen(&[
        "  Copy this session to bob@example.com (Acme)?",
        "",
        "  Continuing this conversation in a new account shares its history, including",
        "  the files that Claude read, with that account. Its organization’s admins may be",
        "  able to read it.",
        "",
        "    Continue",
        "  ❯ Go Back",
        "",
        "  Enter to confirm · Esc to cancel",
    ]);
    assert_eq!(
        confirming(&confirm).moves_to_continue(),
        Some(vec![ARROW_UP])
    );
    assert!(!confirming(&confirm).is_recorded);
    assert!(is_shown(&confirm));
}

#[test]
fn leaves_any_screen_it_does_not_know_exactly_to_the_person() {
    let unknown_option = choose_330(0).replace("Change login", "Sign in as someone else");
    assert_eq!(account_dialog(&unknown_option), None);
    let more_said = choose_330(0).replace(
        "  ❯ Exit Claude Code",
        "  Loops and scheduled tasks can run from then on.\n  ❯ Exit Claude Code",
    );
    assert_eq!(account_dialog(&more_said), None);
    let other_sentence = confirm_330(Some(1)).replace("Claude read", "anyone wrote");
    assert_eq!(account_dialog(&other_sentence), None);
    let third_choice = confirm_330(Some(1)).replace("  ❯ Go Back", "  ❯ Go Back\n    Not now");
    assert_eq!(account_dialog(&third_choice), None);
    let desktop = confirm_330(Some(1)).replace("bob@example.com (Acme)?", "Claude Desktop?");
    assert_eq!(account_dialog(&desktop), None);
    let below = format!("{}\n> something typed", choose_330(0));
    assert_eq!(account_dialog(&below), None);
    let gone = choose_330(0).replace("  Enter to confirm · Esc to exit", "");
    assert_eq!(account_dialog(&gone), None);
    // Still the person's question: the app says so.
    for shown in [&unknown_option, &more_said, &below, &gone] {
        assert!(is_shown(shown));
    }
}

#[test]
fn copies_only_to_the_account_it_says_it_is_signed_in_as() {
    let other = choose_330(0).replace("Logged in as  bob@", "Logged in as  carol@");
    let odd_dont_ask = choose_330(0).replace(
        "    Change login",
        "    Continue, and don't ask again for carol@example.com (Acme)",
    );
    assert_eq!(account_dialog(&odd_dont_ask), None);
    let choose = chosen(&other);
    assert_eq!(choose.copy(), None);
    assert_eq!(choose.moves_to_copy(), None);
    let twice = choose_330(0).replace(
        "    Change login",
        "    Copy to bob@example.com (Acme) and continue",
    );
    assert_eq!(chosen(&twice).copy(), None);
    let no_cursor = choose_330(0).replace("❯", " ");
    assert_eq!(chosen(&no_cursor).moves_to_copy(), None);
}

#[test]
fn a_title_in_the_conversation_above_is_no_dialog() {
    let mut rows = conversation();
    rows.extend([
        "● This session belongs to another account".to_owned(),
        String::new(),
        "❯ ".to_owned(),
    ]);
    assert_eq!(account_dialog(&rows.join("\n")), None);
}

#[test]
fn is_read_from_the_terminal_as_drawn() {
    for (text, cols) in [(choose_330(0), 80), (confirm_330(Some(1)), 52)] {
        let mut screen = Screen::new(cols, 30).unwrap();
        let drawn = format!("\u{1b}[H\u{1b}[2J{}", text.replace('\n', "\r\n"));
        screen.feed(drawn.as_bytes());
        let tail = screen.tail(TAIL_ROWS);
        assert!(is_fresh_enough(&tail), "{tail}");
        assert!(is_shown(&tail));
        assert!(account_dialog(&tail).is_some(), "{tail}");
    }
}
