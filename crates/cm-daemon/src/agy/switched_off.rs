//! What Google says to somebody it switched off, where its program is asked for something or
//! somebody signs in. Conversations know it by the same words.

use cm_model::plain_text::plain_paragraphs;
use cm_proto::{ApiError, ErrorCode, ProviderProblem};
use jiff::Timestamp;

use super::refusal;

const MAX_WORDS: usize = 2_000;
const MAX_PAGE: usize = 2_048;

/// `None` where it says something else.
pub(super) fn suspension(said: &str) -> Option<ProviderProblem> {
    let found = cm_chat::agy::suspension_in(last_error(said))?;
    Some(ProviderProblem::Suspended {
        words: plain_paragraphs(&found.words, MAX_WORDS),
        appeal_page: found.appeal_page.filter(|page| is_page(page)),
        at: Timestamp::now(),
    })
}

/// `account`: its command.
pub(super) fn switched_off(words: &str, page: Option<&str>, account: &str) -> ApiError {
    let message = "Google switched agy off for whoever is signed in";
    let error = refusal(ErrorCode::ProviderSuspended, message, account).with_param("detail", words);
    match page {
        Some(page) => error.with_param("page", page),
        None => error,
    }
}

/// It is opened for the person as it is.
pub(super) fn is_page(page: &str) -> bool {
    page.len() <= MAX_PAGE
        && crate::guest_browser::validate_url(page).is_ok_and(|page| page.scheme() == "https")
}

/// From the last line that begins one: what its log says of the same comes before.
fn last_error(said: &str) -> &str {
    const BEGINS: &str = "Error: ";
    let after_line = said.rfind("\nError: ").map(|at| at + 1);
    let at = after_line.or_else(|| said.starts_with(BEGINS).then_some(0));
    at.map_or(said, |at| &said[at + BEGINS.len()..]).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As people whom Google switched off posted it.
    const WORDS: &str = "Eligibility check failed: PERMISSION_DENIED (code 403): This service has \
                         been disabled in this account for violation of Terms of Service. Please \
                         submit an appeal to continue using this product.";

    #[test]
    fn somebody_switched_off_is_told_in_googles_own_words() {
        let with_page = format!("{WORDS} See https://support.example.com/appeal.");
        let page = Some("https://support.example.com/appeal");
        for (said, expected, page) in [
            (format!("Error: {WORDS}\n"), WORDS, None),
            (
                format!("E0102 03:04:05 server.go:12] {WORDS}\nError: {WORDS}\n"),
                WORDS,
                None,
            ),
            (WORDS.to_owned(), WORDS, None),
            (format!("Error: {with_page}\n"), &*with_page, page),
        ] {
            let Some(ProviderProblem::Suspended {
                words, appeal_page, ..
            }) = suspension(&said)
            else {
                panic!("{said}");
            };
            assert_eq!((&*words, appeal_page.as_deref()), (expected, page));
        }
    }

    #[test]
    fn nobody_is_for_words_about_anything_else() {
        for said in [
            "",
            "Error: not signed in; run 'agy login' to sign in\n",
            "Error: this feature is disabled for your organization\n",
            "Error: please accept the Terms of Service first\n",
            // Of an earlier try, which is over.
            "Error: suspended for violation of the Terms of Service\nError: no such host\n",
        ] {
            assert_eq!(suspension(said), None, "{said}");
        }
    }
}
