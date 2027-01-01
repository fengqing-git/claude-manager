//! Each account's Antigravity, Google's `agy`, beside the others in the same Linux: how far it
//! is, who is signed in and how, what is wrong, its models and its quota. The account's status
//! shows it to clients (`InstanceStatus.providers`), and the database keeps it for while Linux is
//! off. This is not the Antigravity on the person's computer that crews can work with.
//!
//! - Google is only ever asked through the official program, and never by the clock: when
//!   somebody looks, or a turn is over (`look`, `quota`).
//! - A key goes from the client's request into the account's Linux and nowhere else. It is in no
//!   record, error or log, and neither is the address of a sign-in page or the code it shows.
//! - Once Google switched somebody off nothing more is asked for them until the person says so.

mod accounts;
mod change;
pub(crate) mod conversations;
mod known;
mod line;
mod login;
mod look;
mod models;
mod project;
mod quota;
mod ready;
mod seen;
mod sign_in;
mod switched_off;
mod turns;

use cm_model::Provider;
use cm_proto::{ApiError, ErrorCode};

pub(crate) use self::accounts::{Accounts, follow};

const AGY: Provider = Provider::Antigravity;
/// Of what the program says in a line, for the person alone: it can name them.
const MAX_WORDS: usize = 300;

/// `account`: its command.
fn refusal(code: ErrorCode, words: &str, account: &str) -> ApiError {
    ApiError::new(code, words)
        .with_param("provider", AGY.name())
        .with_param("account", account)
}
