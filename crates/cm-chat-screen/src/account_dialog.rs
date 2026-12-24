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
//! - 2.1.353 names the signed-in account on a `Using` row and writes its footers in lower case.
//!   Where one of the two is an API key it says how to go back, between the accounts and the
//!   options, and offers no `Change login`. It may offer `Continue, and don't ask again for
//!   <account>` (never the app's choice: Claude Code would remember it, and taking the person's
//!   consent back could not undo that), and may say on the second screen that the organization's
//!   admins may be able to read the conversation.

use crate::input::{ARROW_DOWN, ARROW_UP};
use crate::js_text;

/// The rows read: the whole dialog, with the conversation's last rows above it.
pub const TAIL_ROWS: usize = 40;

const TITLE: &str = "This session belongs to another account";
const STARTED_AS: &str = "Started as";
const SIGNED_IN_AS: [&str; 2] = ["Logged in as", "Using"];
/// What stands for an account the dialog cannot name.
const UNNAMED: &str = "another account";
const EXIT: &str = "Exit Claude Code";
const CHANGE_LOGIN: &str = "Change login";
const COPY: (&str, &str) = ("Copy to", "and continue");
const DONT_ASK_AGAIN: &str = "Continue, and don't ask again for";
/// How 2.1.353 says to go back to the API key, or the profile, the conversation began with: its
/// first and last words.
const WAY_BACK: (&str, &str) = ("To go back, exit,", "then resume.");
const CONFIRM: (&str, &str) = ("Copy this session to", "?");
const CONTINUE: &str = "Continue";
const GO_BACK: &str = "Go Back";
/// As 2.1.330 writes it.
const FOOTER: &str = "Enter to confirm";
/// What the second screen says, in the versions known.
const SHARES: [&str; 2] = [
    "Continuing this conversation in a new account shares its history, including the files that Claude read, with that account.",
    "Continuing this conversation in a new account shares its history, including the files that Claude read, with that account. Its organization's admins may be able to read it.",
];
/// How the paragraph on either screen starts.
const SAID: [&str; 2] = [WAY_BACK.0, "Continuing this conversation"];
/// Rows a wrapped label or option may take.
const MAX_WRAPPED_ROWS: usize = 4;
/// Rows a wrapped paragraph may take.
const MAX_SAID_ROWS: usize = 2 * MAX_WRAPPED_ROWS;
/// `Started as` is looked for in so many rows under the title: it is the first text there in the
/// versions known, and one to come may say something before it.
const STARTED_AS_WITHIN: usize = 8;
/// How the lines start that Claude Code draws over its dialogs and around its prompt box.
const LINES: [&str; 2] = ["▔▔▔▔▔▔▔▔", "────────"];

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
    /// The account the conversation belongs to, as the dialog names it; `None` where it only
    /// says `another account`.
    pub started_as: Option<String>,
    /// The account Claude Code is signed in as.
    pub signed_in_as: Option<String>,
    pub options: Vec<AccountOption>,
    pub cursor: Option<usize>,
    /// It is exactly as 2.1.330 showed it on a real screen: `Logged in as`, then `Exit Claude
    /// Code`, `Change login` and the copy. 2.1.353's forms never are: the app has not been tried
    /// on them.
    pub is_recorded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmScreen {
    /// The account the conversation would be copied to.
    pub account: String,
    pub options: Vec<ConfirmOption>,
    /// `None` until the screen takes keys.
    pub cursor: Option<usize>,
    /// It is as 2.1.330 showed it on a real screen, with neither 2.1.353's footer nor its
    /// sentence about admins.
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

/// 2.1.353 writes it in lower case.
fn is_footer(row: &str) -> bool {
    row.get(..FOOTER.len())
        .is_some_and(|words| words.eq_ignore_ascii_case(FOOTER))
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
    let end = body.iter().rposition(|row| is_footer(row))?;
    if body[end + 1..].iter().any(|row| !row.is_empty()) {
        return None;
    }
    // Only a screen with 2.1.330's footer may count as recorded, and it gets no leeway.
    let is_330 = body[end].starts_with(FOOTER);
    let body = if is_330 {
        body[..end].to_vec()
    } else {
        set_apart(&body[..end])
    };
    if body[0] == TITLE {
        choose(&body[1..], is_330).map(AccountDialog::Choose)
    } else {
        confirm(&body, is_330).map(AccountDialog::Confirm)
    }
}

/// `rows` with a blank one before the paragraph and before the options: 2.1.353 was recorded
/// without its blank rows, so whether it has them there is not known.
fn set_apart<'a>(rows: &[&'a str]) -> Vec<&'a str> {
    let mut apart = Vec::with_capacity(rows.len() + 2);
    let mut has_options = false;
    for row in rows {
        let (text, _) = marked(row);
        let is_first_option = !has_options && (is_option_start(text) || text == CONTINUE);
        if is_first_option || SAID.iter().any(|start| row.starts_with(*start)) {
            apart.push("");
        }
        has_options |= is_first_option;
        apart.push(*row);
    }
    apart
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

/// The label an account's row starts with.
fn label_of(row: &str) -> Option<&'static str> {
    std::iter::once(STARTED_AS)
        .chain(SIGNED_IN_AS)
        .find(|label| leads_with(row, label))
}

/// Whom the first screen names.
struct Accounts {
    started_as: Option<String>,
    signed_in_as: Option<String>,
    signed_in_label: &'static str,
}

fn accounts(rows: &[&str], is_330: bool) -> Option<Accounts> {
    let mut started_as = None;
    let mut signed_in_as = None;
    let mut signed_in_label = None;
    for line in blocks(rows, |row| label_of(row).is_some())? {
        let label = label_of(&line)?;
        let value = after(&line, label)?.to_owned();
        // With no blank row between, what is said under a name would be read as part of it.
        let is_sentence = !is_330 && value.ends_with(['.', ':', '?', '!']);
        let slot = if label == STARTED_AS {
            &mut started_as
        } else {
            signed_in_label = Some(label);
            &mut signed_in_as
        };
        if value.is_empty() || is_sentence || slot.replace(value).is_some() {
            return None;
        }
    }
    Some(Accounts {
        started_as,
        signed_in_as,
        signed_in_label: signed_in_label?,
    })
}

/// Whether `rows` are the one paragraph known between the accounts and the options.
fn is_way_back(rows: &[&str]) -> bool {
    let said = rows.join(" ");
    rows.len() <= MAX_SAID_ROWS && said.starts_with(WAY_BACK.0) && said.ends_with(WAY_BACK.1)
}

/// The first screen, between its title and its footer; `is_330` where that is 2.1.330's.
fn choose(rows: &[&str], is_330: bool) -> Option<ChooseScreen> {
    let groups: Vec<&[&str]> = rows
        .split(|row| row.is_empty())
        .filter(|group| !group.is_empty())
        .collect();
    let (who, options, has_way_back) = match groups[..] {
        [who, options] => (who, options, false),
        [who, said, options] if is_way_back(said) => (who, options, true),
        _ => return None,
    };
    let Accounts {
        started_as,
        signed_in_as,
        signed_in_label,
    } = accounts(who, is_330)?;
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
    let is_recorded = is_330
        && !has_way_back
        && signed_in_label == SIGNED_IN_AS[0]
        && matches!(
            options[..],
            [
                AccountOption::Exit,
                AccountOption::ChangeLogin,
                AccountOption::Copy(_)
            ]
        );
    Some(ChooseScreen {
        started_as: started_as.filter(|account| account != UNNAMED),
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

/// The second screen, from its title to its footer; `is_330` where that is 2.1.330's.
fn confirm(rows: &[&str], is_330: bool) -> Option<ConfirmScreen> {
    let groups: Vec<&[&str]> = rows
        .split(|row| row.is_empty())
        .filter(|group| !group.is_empty())
        .collect();
    let [title, said, options] = groups[..] else {
        return None;
    };
    if title.len() > MAX_WRAPPED_ROWS || said.len() > MAX_SAID_ROWS {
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
        is_recorded: is_330 && shares == 0,
    })
}

/// Whether a `Screen::fresh_tail` holds a title of the dialog: then it holds everything under it,
/// which is all that tells the dialog, known or not, from a conversation about it.
pub fn is_fresh_enough(fresh: &str) -> bool {
    fresh
        .split('\n')
        .map(unboxed)
        .any(|row| row == TITLE || is_confirm_title(row))
}

/// Whether `screen` shows the dialog at all, known or not: then the person may have to choose.
pub fn is_shown(screen: &str) -> bool {
    let rows: Vec<&str> = screen.split('\n').map(unboxed).collect();
    let title = rows.iter().rposition(|row| *row == TITLE);
    title.is_some_and(|title| is_of_dialog(&rows[title + 1..])) || account_dialog(screen).is_some()
}

/// Whether the rows under a title are the dialog's own. A conversation about it may hold the
/// title without the accounts, or all of it, pasted: then the line over the prompt box, or over
/// another dialog, comes further down.
fn is_of_dialog(under: &[&str]) -> bool {
    let names_accounts = under
        .iter()
        .take(STARTED_AS_WITHIN)
        .any(|row| leads_with(row, STARTED_AS));
    names_accounts && !under.iter().any(|row| is_line(row))
}

fn is_line(row: &str) -> bool {
    LINES.iter().any(|start| row.starts_with(*start))
}

#[cfg(test)]
mod tests;
