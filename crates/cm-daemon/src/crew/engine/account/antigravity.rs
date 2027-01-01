//! What differs where a member, or a goal's 駕駛員, is an account's Antigravity: how its account
//! gets ready, how many of its conversations run at once, and what its failures mean. What the
//! service turned down is never tried again by itself: Google may switch off who insists.

use std::sync::Arc;
use std::time::Duration;

use cm_model::{InstanceId, Provider};
use cm_proto::{
    ApiError, CrewProblem, ErrorCode, ProviderProblem, ProviderQuota, ProviderSignIn,
    ProviderStatus,
};
use jiff::{SignedDuration, Timestamp};

use super::super::select::Unfit;
use super::super::{End, Places, ends};
use super::launch::did_not_start;
use super::run::is_turn;
use super::turns::{Failure, Trouble};
use super::{Accounts, words};
use crate::chat::Live;
use crate::chat::runners::RunnerStatus;
use crate::crew::workers::{agy_family, agy_limited_until};
use crate::mcp::session::is_tools_late;

const AGY: Provider = Provider::Antigravity;
/// How long a check waits for one that was in trouble. One that is installed anew meanwhile is
/// there at a later check.
const CHECK_WAIT: Duration = Duration::from_secs(10);
/// How many of an account's conversations run at once where the account does not say.
const USUAL_CHATS: u32 = 2;
/// A limit that is over within seconds counts as one this long: what is over sooner is taken for
/// one whose end nobody knows.
const SHORTEST_REST: SignedDuration = SignedDuration::from_mins(1);
/// A no ends its whole turn: said to it where the person gave no reason, for it to go on.
pub(super) const DENIED: &str = "Claude Manager: the user turned down what you were about to do, which ended your turn. Do \
     not do the same in another way. Go on with the rest of the task without it; if you cannot, \
     ask.";
pub(super) const LOST: &str = "its Antigravity ended under it";
const NOT_AGAIN: &str = "Antigravity's turn failed, and nothing is tried again by itself";
const MENDED_BY_USER: &str = "nothing is sent to it until the user settles that in the account's \
                              settings";
/// How its words begin where it is over by itself (`cm_chat`'s `agy/failure.rs`): the service
/// could not be reached or gave no answer in time, or the model has no room just now.
const PASSING: [&str; 2] = ["Connection lost \u{b7}", "Overloaded \u{b7}"];

/// Has the account's Linux up and its Antigravity able to begin, unless something is known to
/// keep it from that.
pub(super) async fn ready(accounts: &dyn Accounts, account: InstanceId) -> Result<(), End> {
    let agy = accounts.antigravity().ok_or_else(|| End::CannotStart {
        detail: "Claude Manager is stopping".into(),
    })?;
    if let Some(known) = known_problem(agy.status(account).as_ref()) {
        return Err(unavailable(known));
    }
    let ready = agy.ready(account).await;
    ready.map_err(|error| of_error(&error, agy.quota(account).as_ref()))
}

/// Whether the account's Antigravity could work now. That what kept it from starting is over
/// shows only once it starts: it is tried where Linux runs; elsewhere the next task tries. None
/// of it asks Google anything.
pub(in crate::crew::engine) async fn fitness(
    accounts: &dyn Accounts,
    account: InstanceId,
) -> Result<(), Unfit> {
    let agy = accounts
        .antigravity()
        .ok_or_else(|| unfit(CrewProblem::ProgramMissing))?;
    if let Some(known) = known_problem(agy.status(account).as_ref()) {
        return Err(known);
    }
    if !agy.is_up(account) {
        return Ok(());
    }
    match tokio::time::timeout(CHECK_WAIT, agy.ready(account)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(refused(&error).unwrap_or_else(|| Unfit {
            problem: CrewProblem::CannotStart,
            detail: ends::detail(&said(&error)),
        })),
        Err(_) => Err(Unfit {
            problem: CrewProblem::CannotStart,
            detail: "Antigravity in this account is still getting ready".into(),
        }),
    }
}

/// How many of the account's conversations with Antigravity run at once, and which are at work
/// now. `None` where the account has none.
pub(in crate::crew::engine) fn places(
    accounts: &dyn Accounts,
    account: InstanceId,
) -> Option<Places> {
    let status = accounts.antigravity()?.status(account)?;
    let lives = accounts.chat().map_or_else(Vec::new, |chat| chat.lives());
    Some(places_of(&status, &lives, account))
}

/// The same, as `status` and `lives`, all the conversations there are, say.
pub(in crate::crew) fn places_of(
    status: &ProviderStatus,
    lives: &[Arc<Live>],
    account: InstanceId,
) -> Places {
    let limit = status.chat_limit.map_or(USUAL_CHATS, |limit| limit.limit);
    let at_work = lives.iter().filter(|live| is_at_work(live, account));
    Places {
        limit: usize::try_from(limit).unwrap_or(usize::MAX),
        at_work: at_work.map(|live| live.host.id.clone()).collect(),
    }
}

/// Whether it is one of the account's that nobody could take the place of now: it answers, asks
/// or left something running.
fn is_at_work(live: &Live, account: InstanceId) -> bool {
    let host = &live.host;
    if host.provider != AGY || host.instance != account {
        return false;
    }
    let status = live.runner.status();
    let status = status.borrow();
    status.ended.is_none() && (is_turn(AGY, status.status.state) || !status.tasks.is_empty())
}

/// What ends a conversation before it begins, without trying: the account has no Antigravity any
/// more, nobody is signed in to it, or what the service said of it stands, which only the person
/// changes. Whether what failed to install is there by now is for a try to tell.
pub(in crate::crew) fn known_problem(status: Option<&ProviderStatus>) -> Option<Unfit> {
    let Some(status) = status else {
        return Some(unfit(CrewProblem::ProgramMissing));
    };
    if let Some(known) = status.problem.as_ref().and_then(of_problem) {
        return Some(known);
    }
    is_signed_out(&status.sign_in).then(|| unfit(CrewProblem::SignedOut))
}

fn of_problem(problem: &ProviderProblem) -> Option<Unfit> {
    match problem {
        ProviderProblem::Suspended { words, .. } => Some(suspended(words)),
        ProviderProblem::KeyRefused { words, .. } => Some(key_refused(words)),
        ProviderProblem::SettingsBroken { file, .. } => Some(settings_broken(file)),
        ProviderProblem::Unknown => None,
    }
}

fn is_signed_out(sign_in: &ProviderSignIn) -> bool {
    match sign_in {
        ProviderSignIn::SignedOut | ProviderSignIn::LeftBehind | ProviderSignIn::Ended { .. } => {
            true
        }
        ProviderSignIn::Unread
        | ProviderSignIn::ApiKey { .. }
        | ProviderSignIn::Account { .. }
        | ProviderSignIn::Unknown => false,
    }
}

fn unfit(problem: CrewProblem) -> Unfit {
    Unfit {
        problem,
        detail: words(AGY, problem).into(),
    }
}

fn suspended(words: &str) -> Unfit {
    Unfit {
        problem: CrewProblem::CannotStart,
        detail: with_words(
            &format!("Google switched Antigravity off for this account: {MENDED_BY_USER}"),
            words,
        ),
    }
}

fn key_refused(words: &str) -> Unfit {
    Unfit {
        problem: CrewProblem::SignedOut,
        detail: with_words(
            &format!("The key kept for Antigravity in this account was refused: {MENDED_BY_USER}"),
            words,
        ),
    }
}

/// What stands in the file is the person's, and goes no further.
fn settings_broken(file: &str) -> Unfit {
    Unfit {
        problem: CrewProblem::CannotStart,
        detail: format!("Antigravity in this account cannot read its settings in {file}"),
    }
}

/// `sentence`, then what the service or the program said, if anything.
fn with_words(sentence: &str, words: &str) -> String {
    let words = ends::detail(words);
    if words.is_empty() {
        return format!("{sentence}.");
    }
    format!("{sentence}. It said: {words}")
}

fn unavailable(Unfit { problem, detail }: Unfit) -> End {
    End::Unavailable { problem, detail }
}

/// The error in its own words, which come beside the message.
fn said(error: &ApiError) -> String {
    match error.param("detail") {
        Some(detail) if !detail.trim().is_empty() => format!("{}: {detail}", error.message),
        _ => error.message.clone(),
    }
}

/// What an error says of the account as a whole.
fn refused(error: &ApiError) -> Option<Unfit> {
    let detail = error.param("detail").unwrap_or_default();
    Some(match error.code {
        ErrorCode::ProviderSignedOut => unfit(CrewProblem::SignedOut),
        ErrorCode::ProviderNotInstalled | ErrorCode::ProviderMissing => {
            unfit(CrewProblem::ProgramMissing)
        }
        ErrorCode::ProviderSuspended => suspended(detail),
        ErrorCode::ProviderKeyRefused => key_refused(detail),
        ErrorCode::ProviderSettingsBroken => {
            settings_broken(error.param("file").unwrap_or("its settings file"))
        }
        _ => return None,
    })
}

/// What kept a conversation from beginning, as the account or its runner says it.
pub(in crate::crew) fn of_error(error: &ApiError, quota: Option<&ProviderQuota>) -> End {
    if let Some(refused) = refused(error) {
        return unavailable(refused);
    }
    if is_tools_late(error) {
        // Tried again as it is, with all it was to be told (`run::busy`).
        return End::CannotStart {
            detail: error.message.clone(),
        };
    }
    match error.code {
        // As many run as may, and none of them could make room.
        ErrorCode::ChatLimitReached => End::ChatsFull,
        ErrorCode::ProviderConversationMissing => End::ConversationGone {
            detail: ends::detail(&error.message),
        },
        ErrorCode::ProviderQuotaReached => limit(None, None, &said(error), quota),
        ErrorCode::ProviderFolderNotTrusted => End::Exited {
            detail: not_let_work(error).unwrap_or_default(),
        },
        _ => ends::of_start(&said(error)),
    }
}

/// Nobody sees a card in a conversation of the crew: the person is told where to say that it may
/// work in the folder. None for any other error.
pub(in crate::crew) fn not_let_work(error: &ApiError) -> Option<String> {
    (error.code == ErrorCode::ProviderFolderNotTrusted).then(|| {
        let folder = error.param("folder").unwrap_or("this project's folder");
        format!(
            "Nobody said yet that this account's Antigravity may work in {folder}. The user says \
             so by starting a conversation with it in that folder; then a message here has it go \
             on"
        )
    })
}

/// Whether a turn failed on something that is over by itself, and may well go on as it is in a
/// while. By how its words begin: further on they may quote anything, a used-up limit too.
pub(in crate::crew) fn passes(failure: &Failure) -> bool {
    failure.limit.is_none()
        && failure.trouble.is_none()
        && PASSING.iter().any(|words| failure.words.starts_with(words))
}

/// A turn that failed. What its notice says of the reason counts, and its words only where they
/// say that it passes or what the service has against this conversation alone: they may quote
/// anything.
pub(in crate::crew) fn of_turn(failure: &Failure, quota: Option<&ProviderQuota>) -> End {
    if let Some(used_up) = failure.limit {
        return limit(
            failure.group.as_deref(),
            used_up.until,
            &failure.words,
            quota,
        );
    }
    match failure.trouble {
        Some(Trouble::Suspended) => unavailable(suspended(&failure.words)),
        Some(Trouble::KeyRefused) => unavailable(key_refused(&failure.words)),
        Some(Trouble::SignedOut) => unavailable(unfit(CrewProblem::SignedOut)),
        Some(Trouble::KeptRetrying) => failed(&failure.words),
        None if passes(failure) => End::Transient {
            detail: ends::detail(&failure.words),
        },
        None => match ends::of_turn(&failure.words) {
            end @ (End::Refused { .. } | End::Exited { .. }) => end,
            _ => failed(&failure.words),
        },
    }
}

fn failed(words: &str) -> End {
    End::Exited {
        detail: with_words(NOT_AGAIN, words),
    }
}

/// `group` of the account's models is used up: until the service said, or as the account's
/// quota was last read.
fn limit(
    group: Option<&str>,
    until: Option<Timestamp>,
    words: &str,
    quota: Option<&ProviderQuota>,
) -> End {
    let now = Timestamp::now();
    let family = group.and_then(agy_family);
    let until = until
        .map(|until| until.max(now.saturating_add(SHORTEST_REST).unwrap_or(until)))
        .or_else(|| agy_limited_until(quota?, family, now));
    let whose = family.map_or_else(String::new, |family| format!("'s {family} models"));
    let sentence = format!("The quota of Antigravity{whose} in this account is used up");
    let sentence = if until.is_some() {
        sentence
    } else {
        format!("{sentence}, and nobody said until when")
    };
    End::Limit {
        until,
        detail: with_words(&sentence, words),
    }
}

/// A conversation that ended without being asked to: it was not opened, or its program is gone,
/// for `failure`. `account` and `quota`: how the account's Antigravity stood then.
pub(in crate::crew) fn of_ended(
    conversation: &RunnerStatus,
    failure: Option<ApiError>,
    account: Option<&ProviderStatus>,
    quota: Option<&ProviderQuota>,
    went_live: bool,
) -> End {
    if conversation.refused.is_some()
        && let Some(error) = &failure
    {
        return of_error(error, quota);
    }
    if let Some(words) = &conversation.last_words {
        return ends::of_exit("before it was ready", words, went_live);
    }
    if let Some(known) = known_problem(account) {
        return unavailable(known);
    }
    if went_live {
        // The conversation is there still: it goes on in it.
        return End::Transient {
            detail: LOST.into(),
        };
    }
    did_not_start(failure, "Antigravity did not start")
}

#[cfg(test)]
#[path = "antigravity_tests.rs"]
mod tests;
