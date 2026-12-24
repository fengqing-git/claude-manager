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

const KEY: &str = "API key (ANTHROPIC_API_KEY)";
const ME: &str = "me@example.com (Example)";

/// How 2.1.353 says to go back to an API key, recorded 160 columns wide.
const TURN_THE_KEY_ON: &str = "  To go back, exit, turn the API key on or off (shell, settings, or \
                               /config in a new session), then resume.";

/// 2.1.353's first screen where an API key began the conversation, recorded 160 columns wide:
/// its title, the accounts, how to go back, the options and the footer.
const FROM_A_KEY: [&[&str]; 5] = [
    &["  This session belongs to another account"],
    &[
        "  Started as    API key (ANTHROPIC_API_KEY)",
        "  Using         me@example.com (Example)",
    ],
    &[TURN_THE_KEY_ON],
    &[
        "  ❯ Exit Claude Code",
        "    Copy to me@example.com (Example) and continue",
    ],
    &["  enter to confirm · esc to exit"],
];

/// `FROM_A_KEY` 44 columns wide, wrapped as 2.1.330 wraps.
const FROM_A_KEY_NARROW: [&[&str]; 5] = [
    &["  This session belongs to another account"],
    &[
        "  Started as    API key",
        "  (ANTHROPIC_API_KEY)",
        "  Using         me@example.com (Example)",
    ],
    &[
        "  To go back, exit, turn the API key on or",
        "  off (shell, settings, or /config in a",
        "  new session), then resume.",
    ],
    &[
        "  ❯ Exit Claude Code",
        "    Copy to me@example.com (Example) and",
        "    continue",
    ],
    &["  enter to confirm · esc to exit"],
];

/// The other way round: an API key goes on with what a sign-in began. The accounts are as
/// recorded; how to go back and the options were not, and are taken to be as in `FROM_A_KEY`.
const TO_A_KEY: [&[&str]; 5] = [
    &["  This session belongs to another account"],
    &[
        "  Started as    another account",
        "  Using         API key (ANTHROPIC_API_KEY)",
    ],
    &[TURN_THE_KEY_ON],
    &[
        "  ❯ Exit Claude Code",
        "    Copy to API key (ANTHROPIC_API_KEY) and continue",
    ],
    &["  enter to confirm · esc to exit"],
];

/// 2.1.353's second screen after `FROM_A_KEY`, recorded: its title, what it says, the options and
/// the footer.
const COPY_FROM_A_KEY: [&[&str]; 4] = [
    &["  Copy this session to me@example.com (Example)?"],
    &[
        "  Continuing this conversation in a new account shares its history, including the files \
         that Claude read, with that account.",
    ],
    &["    Continue", "  ❯ Go Back"],
    &["  enter to confirm · esc to cancel"],
];

/// `COPY_FROM_A_KEY` 44 columns wide.
const COPY_FROM_A_KEY_NARROW: [&[&str]; 4] = [
    &["  Copy this session to me@example.com", "  (Example)?"],
    &[
        "  Continuing this conversation in a new",
        "  account shares its history, including",
        "  the files that Claude read, with that",
        "  account.",
    ],
    &["    Continue", "  ❯ Go Back"],
    &["  enter to confirm · esc to cancel"],
];

/// Blank rows after the title, the accounts, how to go back and the options. The recordings kept
/// none, so all of these must do: none at all, as many as 2.1.330 has, and none on one side of how
/// to go back or on both.
const SPACINGS: [[usize; 4]; 5] = [
    [0, 0, 0, 0],
    [1, 1, 1, 2],
    [1, 0, 1, 2],
    [1, 1, 0, 2],
    [1, 0, 0, 2],
];

/// `blocks` one under another, with as many blank rows after each as `blanks` says.
fn spaced<'a>(blocks: &[&[&'a str]], blanks: &[usize]) -> Vec<&'a str> {
    let mut rows: Vec<&'a str> = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        rows.extend_from_slice(block);
        rows.resize(rows.len() + blanks.get(index).copied().unwrap_or(0), "");
    }
    rows
}

fn stacked(blocks: &[&[&str]], blanks: &[usize]) -> String {
    screen(&spaced(blocks, blanks))
}

/// What 2.1.353 draws under a conversation: the box one types in.
const PROMPT_BOX: [&str; 5] = [
    "",
    "──────────────────────────────────────────────── FIRST QUESTION ",
    "❯",
    "────────────────────────────────────────────────────────────────",
    "  ⏸ manual mode on · ? for shortcuts",
];

/// Another of its dialogs, which it draws in place of that box.
const OTHER_DIALOG: [&str; 6] = [
    "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔",
    "  Switch model?",
    "",
    "  ❯ 1. Yes, switch to Sonnet 5.5",
    "    2. No, go back",
    "  enter to confirm · esc to cancel",
];

/// A conversation about the dialog: `quote` in Claude's answer, then `end`.
fn chat(quote: &[&str], end: &[&str]) -> String {
    let mut rows = conversation();
    rows.extend(["● Claude Code asks it like this:".to_owned(), String::new()]);
    rows.extend(quote.iter().chain(end).map(|row| (*row).to_owned()));
    rows.join("\n")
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
fn reads_2_1_353s_first_screen_where_an_api_key_began_the_conversation() {
    for blocks in [FROM_A_KEY, FROM_A_KEY_NARROW] {
        for blanks in SPACINGS {
            let text = stacked(&blocks, &blanks);
            let choose = chosen(&text);
            assert_eq!(choose.started_as.as_deref(), Some(KEY), "{text}");
            assert_eq!(choose.signed_in_as.as_deref(), Some(ME), "{text}");
            assert_eq!(
                choose.options,
                [AccountOption::Exit, AccountOption::Copy(ME.to_owned())],
                "{text}"
            );
            assert_eq!(choose.cursor, Some(0), "{text}");
            assert_eq!(choose.copy_account(), Some(ME), "{text}");
            assert!(is_shown(&text), "{text}");
        }
    }
}

#[test]
fn reads_2_1_353s_first_screen_where_an_api_key_goes_on_with_the_conversation() {
    for blanks in SPACINGS {
        let text = stacked(&TO_A_KEY, &blanks);
        let choose = chosen(&text);
        assert_eq!(choose.started_as, None, "it names nobody:\n{text}");
        assert_eq!(choose.signed_in_as.as_deref(), Some(KEY), "{text}");
        assert_eq!(
            choose.options,
            [AccountOption::Exit, AccountOption::Copy(KEY.to_owned())],
            "{text}"
        );
        assert_eq!(choose.moves_to_copy(), Some(vec![ARROW_DOWN]), "{text}");
        assert!(is_shown(&text), "{text}");
    }
}

#[test]
fn reads_2_1_353s_second_screen_with_its_footer_in_lower_case() {
    for blocks in [COPY_FROM_A_KEY, COPY_FROM_A_KEY_NARROW] {
        for blanks in [[0, 0, 0], [1, 1, 2]] {
            let text = stacked(&blocks, &blanks);
            let confirm = confirming(&text);
            assert_eq!(confirm.account, ME, "{text}");
            assert_eq!(
                confirm.options,
                [ConfirmOption::Continue, ConfirmOption::GoBack],
                "{text}"
            );
            assert_eq!(confirm.moves_to_continue(), Some(vec![ARROW_UP]), "{text}");
            assert!(is_shown(&text), "{text}");
        }
    }
}

/// The app presses keys on recorded screens only.
#[test]
fn counts_no_screen_with_2_1_353s_footer_or_its_way_back_as_recorded() {
    for blanks in SPACINGS {
        for blocks in [FROM_A_KEY, FROM_A_KEY_NARROW, TO_A_KEY] {
            assert!(!chosen(&stacked(&blocks, &blanks)).is_recorded);
        }
    }
    for blanks in [[0, 0, 0], [1, 1, 2]] {
        assert!(!confirming(&stacked(&COPY_FROM_A_KEY, &blanks)).is_recorded);
    }
    // Nothing else changed from 2.1.330's.
    let lower = |text: String| text.replace("Enter to confirm · Esc", "enter to confirm · esc");
    assert!(!chosen(&lower(choose_330(0))).is_recorded);
    assert!(!confirming(&lower(confirm_330(Some(1)))).is_recorded);
    let exit = "  ❯ Exit Claude Code";
    let with_way_back = choose_330(0).replace(exit, &format!("{TURN_THE_KEY_ON}\n\n{exit}"));
    assert!(!chosen(&with_way_back).is_recorded);
    // Blank rows may be missing in 2.1.353's only.
    let close = confirm_330(Some(1)).replace("account.\n\n", "account.\n");
    assert_eq!(account_dialog(&close), None);
}

#[test]
fn allows_only_the_way_back_and_only_between_the_accounts_and_the_options() {
    let [title, who, way_back, options, footer] = FROM_A_KEY;
    let elsewhere: [&[&[&str]]; 3] = [
        &[title, way_back, who, options, footer],
        &[title, who, options, way_back, footer],
        &[title, who, way_back, way_back, options, footer],
    ];
    for blocks in elsewhere {
        for blanks in [[0; 6], [1; 6]] {
            let text = stacked(blocks, &blanks);
            assert_eq!(account_dialog(&text), None, "{text}");
            assert!(is_shown(&text), "{text}");
        }
    }
    let mut endless = vec!["  To go back, exit,"];
    endless.resize(MAX_SAID_ROWS, "  and so on,");
    endless.push("  then resume.");
    let other_words: [&[&str]; 4] = [
        &["  Loops and scheduled tasks can run from then on."],
        &["  To go back, exit, and sign in as someone else."],
        &["  Or else: To go back, exit, sign in as someone else, then resume."],
        &endless,
    ];
    for said in other_words {
        for blanks in SPACINGS {
            let text = stacked(&[title, who, said, options, footer], &blanks);
            assert_eq!(account_dialog(&text), None, "{text}");
            assert!(is_shown(&text), "{text}");
        }
    }
}

#[test]
fn takes_no_row_with_a_label_it_does_not_know_for_the_rest_of_a_name() {
    for blanks in SPACINGS {
        let text = stacked(&FROM_A_KEY, &blanks).replace("Using    ", "Acting as");
        assert_eq!(account_dialog(&text), None, "{text}");
        assert!(is_shown(&text), "{text}");
    }
}

/// Between two sign-ins 2.1.353 says nothing more (its strings; no such screen was recorded).
#[test]
fn reads_2_1_353s_first_screen_without_the_way_back() {
    let dialog: [&[&str]; 4] = [
        FROM_A_KEY[0],
        &[
            "  Started as    alice@example.com (Acme)",
            "  Using         me@example.com (Example)",
        ],
        &[
            "  ❯ Exit Claude Code",
            "    Change login",
            "    Copy to me@example.com (Example) and continue",
        ],
        FROM_A_KEY[4],
    ];
    for blanks in [[0, 0, 0], [1, 1, 2]] {
        let choose = chosen(&stacked(&dialog, &blanks));
        assert_eq!(
            choose.started_as.as_deref(),
            Some("alice@example.com (Acme)")
        );
        assert_eq!(choose.signed_in_as.as_deref(), Some(ME));
        assert_eq!(choose.copy(), Some(2));
        assert!(!choose.is_recorded);
    }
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
fn a_conversation_about_the_dialog_shows_none() {
    let words: [&[&str]; 4] = [
        &["  This session belongs to another account"],
        &[
            "  This session belongs to another account",
            "  is its title. Two rows under it name who began the conversation (Started as) and",
            "  whom Claude Code runs as (Using), then come the options.",
        ],
        &[
            "  This session belongs to another account",
            "",
            "  Enter to confirm, says its last row, and Esc to exit.",
        ],
        &[
            "  This session belongs to another account",
            "",
            "  enter to confirm · esc to exit",
        ],
    ];
    for quote in words {
        for end in [&PROMPT_BOX[..], &OTHER_DIALOG[..], &[]] {
            let text = chat(quote, end);
            assert_eq!(account_dialog(&text), None, "{text}");
            assert!(!is_shown(&text), "{text}");
        }
    }
    let mut far = vec!["  and so on"; STARTED_AS_WITHIN + 1];
    far.insert(0, "  This session belongs to another account");
    far.push("  Started as    me@example.com (Example)");
    assert!(!is_shown(&chat(&far, &[])));
}

#[test]
fn a_dialog_pasted_whole_into_a_conversation_is_not_shown() {
    let recorded = choose_330(0);
    let recorded: Vec<&str> = recorded.split('\n').collect();
    for quote in [
        recorded.clone(),
        spaced(&FROM_A_KEY, &SPACINGS[0]),
        spaced(&FROM_A_KEY_NARROW, &SPACINGS[1]),
        spaced(&TO_A_KEY, &SPACINGS[1]),
    ] {
        for end in [&PROMPT_BOX[..], &OTHER_DIALOG[..]] {
            let text = chat(&quote, end);
            assert_eq!(account_dialog(&text), None, "{text}");
            assert!(!is_shown(&text), "{text}");
        }
    }
    // The dialog itself, under a conversation that holds it too.
    let asked = format!(
        "{}\n{}",
        chat(&recorded, &[]),
        stacked(&FROM_A_KEY, &SPACINGS[1])
    );
    assert_eq!(chosen(&asked).started_as.as_deref(), Some(KEY));
    assert!(is_shown(&asked));
}

/// Its first rows may be the conversation's own words; from its accounts on it is shown, and
/// stays so however much more of it is drawn.
#[test]
fn a_dialog_still_being_drawn_is_shown_from_its_accounts_on() {
    let text = stacked(&FROM_A_KEY, &SPACINGS[1]);
    let rows: Vec<&str> = text.split('\n').collect();
    let accounts = rows
        .iter()
        .position(|row| row.contains(STARTED_AS))
        .unwrap();
    for drawn in 1..=rows.len() {
        let part = rows[..drawn].join("\n");
        assert_eq!(is_shown(&part), drawn > accounts, "{part}");
    }
}

/// No version known draws a box around it, so it is not read there, but the person's to answer.
#[test]
fn a_dialog_in_a_box_is_shown() {
    let edge = "─".repeat(62);
    let mut rows = vec![format!("╭{edge}╮")];
    for row in spaced(&FROM_A_KEY_NARROW, &SPACINGS[1]) {
        rows.push(format!("│{row:<62}│"));
    }
    rows.push(format!("╰{edge}╯"));
    let text = screen(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(account_dialog(&text), None, "{text}");
    assert!(is_shown(&text), "{text}");
}

/// After a resize only the rows drawn since are read (`Screen::fresh_tail`).
#[test]
fn fresh_rows_with_the_title_say_what_the_whole_screen_does() {
    for text in [
        choose_330(0),
        confirm_330(Some(1)),
        stacked(&FROM_A_KEY, &SPACINGS[1]),
        stacked(&COPY_FROM_A_KEY, &[1, 1, 2]),
        chat(FROM_A_KEY[0], &PROMPT_BOX),
        chat(&spaced(&FROM_A_KEY, &SPACINGS[1]), &PROMPT_BOX),
    ] {
        let rows: Vec<&str> = text.split('\n').collect();
        let mut read = 0;
        for from in 0..rows.len() {
            let fresh = rows[from..].join("\n");
            if is_fresh_enough(&fresh) {
                assert_eq!(account_dialog(&fresh), account_dialog(&text), "{fresh}");
                assert_eq!(is_shown(&fresh), is_shown(&text), "{fresh}");
                read += 1;
            }
        }
        assert!(read > 0 && read < rows.len(), "{text}");
    }
}

#[test]
fn is_read_from_the_terminal_as_drawn() {
    for (text, cols) in [
        (choose_330(0), 80),
        (confirm_330(Some(1)), 52),
        (stacked(&FROM_A_KEY, &SPACINGS[1]), 160),
        (stacked(&FROM_A_KEY_NARROW, &SPACINGS[1]), 44),
        (stacked(&COPY_FROM_A_KEY, &[1, 1, 2]), 160),
        (stacked(&COPY_FROM_A_KEY_NARROW, &[1, 1, 2]), 44),
    ] {
        let mut screen = Screen::new(cols, 30).unwrap();
        let drawn = format!("\u{1b}[H\u{1b}[2J{}", text.replace('\n', "\r\n"));
        screen.feed(drawn.as_bytes());
        let tail = screen.tail(TAIL_ROWS);
        assert!(is_fresh_enough(&tail), "{tail}");
        assert!(is_shown(&tail));
        assert!(account_dialog(&tail).is_some(), "{tail}");
    }
}
