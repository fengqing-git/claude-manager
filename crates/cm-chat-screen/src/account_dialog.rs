//! Claude Code's question when the conversation it resumes belongs to another account than the
//! one it is signed in as, and where its cursor is (`docs/cross-account.md`). The daemon answers
//! it only where the person agreed for the organization both accounts belong to; otherwise, and
//! for any screen that is not exactly one of these, the person chooses.
//!
//! - 2.1.330: titled `This session belongs to another account`, with `Started as` and
//!   `Logged in as` rows, then `Exit Claude Code`, `Change login` and `Copy to <account> and
//!   continue`, unnumbered, the cursor on the first. Choosing the copy asks `Copy this session to
//!   <account>?` with `Continue` and `Go Back`; no option has the cursor until it takes keys,
//!   half a second after it opens, and then `Go Back` has it.
//! - 2.1.353 may name the signed-in account on a `Using` row, may offer `Continue, and don't ask
//!   again for <account>` (never the app's choice: Claude Code would remember it, and taking the
//!   person's consent back could not undo that), and says on the second screen that the
//!   organization's admins may be able to read the conversation.

use crate::input::{ARROW_DOWN, ARROW_UP};
use crate::js_text;

/// The rows read: the whole dialog, with the conversation's last rows above it.
pub const TAIL_ROWS: usize = 40;

const TITLE: &str = "This session belongs to another account";
const STARTED_AS: &str = "Started as";
const SIGNED_IN_AS: [&str; 2] = ["Logged in as", "Using"];
const EXIT: &str = "Exit Claude Code";
const CHANGE_LOGIN: &str = "Change login";
const COPY: (&str, &str) = ("Copy to", "and continue");
const DONT_ASK_AGAIN: &str = "Continue, and don't ask again for";
const CONFIRM: (&str, &str) = ("Copy this session to", "?");
const CONTINUE: &str = "Continue";
const GO_BACK: &str = "Go Back";
const FOOTER: &str = "Enter to confirm";
/// What the second screen says, in the versions known.
const SHARES: [&str; 2] = [
    "Continuing this conversation in a new account shares its history, including the files that Claude read, with that account.",
    "Continuing this conversation in a new account shares its history, including the files that Claude read, with that account. Its organization's admins may be able to read it.",
];
/// Rows a wrapped label or option may take.
const MAX_WRAPPED_ROWS: usize = 4;

/// An option of the first screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountOption {
    Exit,
    ChangeLogin,
    /// `Copy to <account> and continue`.
    Copy(String),
    /// `Continue, and don't ask again for <account>`.
    DontAskAgain(String),
}

/// An option of the second screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmOption {
    Continue,
    GoBack,
}

/// Which of the two screens the dialog shows, as far as it is exactly one the app knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountDialog {
    Choose(ChooseScreen),
    Confirm(ConfirmScreen),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChooseScreen {
    /// The account the conversation belongs to, as the dialog names it.
    pub started_as: Option<String>,
    /// The account Claude Code is signed in as.
    pub signed_in_as: Option<String>,
    pub options: Vec<AccountOption>,
    pub cursor: Option<usize>,
    /// It is exactly as 2.1.330 showed it on a real screen: `Logged in as`, then `Exit Claude
    /// Code`, `Change login` and the copy. Other forms are read from 2.1.353's strings only.
    pub is_recorded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmScreen {
    /// The account the conversation would be copied to.
    pub account: String,
    pub options: Vec<ConfirmOption>,
    /// `None` until the screen takes keys.
    pub cursor: Option<usize>,
    /// It says what 2.1.330 said on a real screen, not 2.1.353's sentence about admins.
    pub is_recorded: bool,
}

impl ChooseScreen {
    /// The copy option's place, when there is exactly one and it names the account the dialog
    /// says Claude Code is signed in as.
    pub fn copy(&self) -> Option<usize> {
        let mut copies = self
            .options
            .iter()
            .enumerate()
            .filter_map(|(index, option)| {
                matches!(option, AccountOption::Copy(_)).then_some(index)
            });
        let index = copies.next()?;
        if copies.next().is_some() {
            return None;
        }
        let AccountOption::Copy(account) = &self.options[index] else {
            return None;
        };
        let signed_in = self.signed_in_as.as_deref()?;
        (squeezed(account) == squeezed(signed_in)).then_some(index)
    }

    /// The account the copy would go to.
    pub fn copy_account(&self) -> Option<&str> {
        match &self.options[self.copy()?] {
            AccountOption::Copy(account) => Some(account),
            _ => None,
        }
    }

    /// The keys that move the cursor to the copy option: none when it is there already.
    pub fn moves_to_copy(&self) -> Option<Vec<&'static [u8]>> {
        moves(self.cursor?, self.copy()?)
    }
}

impl ConfirmScreen {
    /// The keys that move the cursor to `Continue`, once the screen takes keys.
    pub fn moves_to_continue(&self) -> Option<Vec<&'static [u8]>> {
        let target = self
            .options
            .iter()
            .position(|option| *option == ConfirmOption::Continue)?;
        moves(self.cursor?, target)
    }

    pub fn is_on_continue(&self) -> bool {
        self.moves_to_continue()
            .is_some_and(|moves| moves.is_empty())
    }
}

fn moves(from: usize, to: usize) -> Option<Vec<&'static [u8]>> {
    let key = if to > from { ARROW_DOWN } else { ARROW_UP };
    Some(vec![key; from.abs_diff(to)])
}

/// The text without any whitespace, for comparing what the terminal may have wrapped.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !js_text::is_space(*c)).collect()
}

/// A row without the box a dialog may be drawn in, nor the spaces around it.
fn unboxed(row: &str) -> &str {
    js_text::trim(js_text::trim(row).trim_matches('│'))
}

/// An option row's text and whether the cursor is on it.
fn marked(row: &str) -> (&str, bool) {
    let row = unboxed(row);
    let (row, has_cursor) = match row.strip_prefix('❯') {
        Some(rest) => (js_text::trim(rest), true),
        None => (row, false),
    };
    let text = match row.split_once(". ") {
        Some((number, rest))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            js_text::trim(rest)
        }
        _ => row,
    };
    (text, has_cursor)
}

/// Whether `text` starts with the words `lead`, alone on its row or followed by more.
fn leads_with(text: &str, lead: &str) -> bool {
    text.strip_prefix(lead)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(js_text::is_space))
}

/// What follows the words `lead`, without the spaces between.
fn after<'a>(text: &'a str, lead: &str) -> Option<&'a str> {
    leads_with(text, lead).then(|| js_text::trim(&text[lead.len()..]))
}

fn is_confirm_title(row: &str) -> bool {
    leads_with(row, CONFIRM.0) && !row.starts_with("Copy this session to Claude")
}

fn is_option_start(text: &str) -> bool {
    text == EXIT
        || text == CHANGE_LOGIN
        || leads_with(text, COPY.0)
        || leads_with(text, DONT_ASK_AGAIN)
}

/// The dialog `screen` shows at its bottom, if it shows exactly one the app knows.
pub fn account_dialog(screen: &str) -> Option<AccountDialog> {
    let rows: Vec<&str> = screen.split('\n').map(unboxed).collect();
    let start = rows
        .iter()
        .rposition(|row| *row == TITLE || is_confirm_title(row))?;
    let body = &rows[start..];
    let end = body.iter().rposition(|row| row.starts_with(FOOTER))?;
    if body[end + 1..].iter().any(|row| !row.is_empty()) {
        return None;
    }
    if body[0] == TITLE {
        choose(&body[1..end]).map(AccountDialog::Choose)
    } else {
        confirm(&body[..end]).map(AccountDialog::Confirm)
    }
}

/// The rows of a block, wrapped rows joined: each starts with one of `starts`.
fn blocks(rows: &[&str], starts: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let mut found: Vec<(String, usize)> = Vec::new();
    for row in rows {
        if starts(row) {
            found.push(((*row).to_owned(), 1));
            continue;
        }
        let (last, count) = found.last_mut()?;
        *count += 1;
        if *count > MAX_WRAPPED_ROWS {
            return None;
        }
        last.push(' ');
        last.push_str(row);
    }
    Some(found.into_iter().map(|(text, _)| text).collect())
}

/// The first screen, between its title and its footer.
fn choose(rows: &[&str]) -> Option<ChooseScreen> {
    let groups: Vec<&[&str]> = rows
        .split(|row| row.is_empty())
        .filter(|group| !group.is_empty())
        .collect();
    let [who, options] = groups[..] else {
        return None;
    };
    let mut started_as = None;
    let mut signed_in_as = None;
    let mut signed_in_label = None;
    let label_of = |row: &str| {
        std::iter::once(STARTED_AS)
            .chain(SIGNED_IN_AS)
            .find(|label| leads_with(row, label))
    };
    for line in blocks(who, |row| label_of(row).is_some())? {
        let label = label_of(&line)?;
        let value = after(&line, label)?.to_owned();
        let slot = if label == STARTED_AS {
            &mut started_as
        } else {
            signed_in_label = Some(label);
            &mut signed_in_as
        };
        if value.is_empty() || slot.replace(value).is_some() {
            return None;
        }
    }
    let marks: Vec<(&str, bool)> = options.iter().map(|row| marked(row)).collect();
    let texts: Vec<&str> = marks.iter().map(|(text, _)| *text).collect();
    let mut cursor = None;
    let mut count = 0;
    for (text, has_cursor) in &marks {
        if is_option_start(text) {
            if *has_cursor {
                cursor = Some(count);
            }
            count += 1;
        } else if *has_cursor {
            return None;
        }
    }
    let shown = [started_as.as_deref(), signed_in_as.as_deref()];
    let options = blocks(&texts, is_option_start)?
        .iter()
        .map(|text| option(text, shown))
        .collect::<Option<Vec<_>>>()?;
    let is_recorded = signed_in_label == Some(SIGNED_IN_AS[0])
        && matches!(
            options[..],
            [
                AccountOption::Exit,
                AccountOption::ChangeLogin,
                AccountOption::Copy(_)
            ]
        );
    Some(ChooseScreen {
        started_as,
        signed_in_as,
        options,
        cursor,
        is_recorded,
    })
}

/// An option's joined text; `shown` are the accounts the dialog names, one of which `don't ask
/// again` must name too.
fn option(text: &str, shown: [Option<&str>; 2]) -> Option<AccountOption> {
    if text == EXIT {
        return Some(AccountOption::Exit);
    }
    if text == CHANGE_LOGIN {
        return Some(AccountOption::ChangeLogin);
    }
    if let Some(account) = after(text, DONT_ASK_AGAIN) {
        let is_shown = shown
            .iter()
            .flatten()
            .any(|shown| squeezed(shown) == squeezed(account));
        return is_shown.then(|| AccountOption::DontAskAgain(account.to_owned()));
    }
    let account = after(text, COPY.0)?.strip_suffix(COPY.1)?;
    let account = js_text::trim(account);
    (!account.is_empty() && account.ends_with(|c: char| !js_text::is_space(c)))
        .then(|| AccountOption::Copy(account.to_owned()))
}

/// The second screen, from its title to its footer.
fn confirm(rows: &[&str]) -> Option<ConfirmScreen> {
    let groups: Vec<&[&str]> = rows
        .split(|row| row.is_empty())
        .filter(|group| !group.is_empty())
        .collect();
    let [title, said, options] = groups[..] else {
        return None;
    };
    if title.len() > MAX_WRAPPED_ROWS || said.len() > 2 * MAX_WRAPPED_ROWS {
        return None;
    }
    let title = title.join(" ");
    let account = js_text::trim(after(&title, CONFIRM.0)?.strip_suffix(CONFIRM.1)?);
    let said = said.join(" ").replace('’', "'");
    let shares = SHARES
        .iter()
        .position(|known| squeezed(known) == squeezed(&said))?;
    let mut cursor = None;
    let mut found = Vec::new();
    for row in options {
        let (text, has_cursor) = marked(row);
        let option = match text {
            CONTINUE => ConfirmOption::Continue,
            GO_BACK => ConfirmOption::GoBack,
            _ => return None,
        };
        if has_cursor {
            cursor = Some(found.len());
        }
        found.push(option);
    }
    let is_pair = found.len() == 2
        && found.contains(&ConfirmOption::Continue)
        && found.contains(&ConfirmOption::GoBack);
    (is_pair && !account.is_empty()).then(|| ConfirmScreen {
        account: account.to_owned(),
        options: found,
        cursor,
        is_recorded: shares == 0,
    })
}

/// Whether a `Screen::fresh_tail` holds a title of the dialog: then it holds everything under it.
pub fn is_fresh_enough(fresh: &str) -> bool {
    fresh
        .split('\n')
        .map(unboxed)
        .any(|row| row == TITLE || is_confirm_title(row))
}

/// Whether `screen` shows the dialog at all, known or not: then the person may have to choose.
pub fn is_shown(screen: &str) -> bool {
    screen.split('\n').map(unboxed).any(|row| row == TITLE) || account_dialog(screen).is_some()
}

#[cfg(test)]
mod tests;
