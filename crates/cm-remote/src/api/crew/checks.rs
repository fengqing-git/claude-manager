//! How the computer reads the requests about 協作 its second phone version added: strictly, as
//! every other (`validate.rs`). Words for a conversation hold no control characters but line
//! breaks and tabs, and do not start with `/`: a slash command goes to a conversation at the
//! computer only.

use super::validate::{
    bytes, check, cursor, goal, key, line, member, message, project, reads, task,
};
use super::words::CrewClosedHow;
use super::{
    AnswerCrewAsk, ApproveCrewCommand, CancelCrewWatch, CleanCrewOldWorktrees, CrewAgentsQuery,
    CrewBatch, CrewBatchAction, CrewDigestQuery, CrewHandInStep, CrewJobsQuery, CrewMachinesQuery,
    CrewOldWorktreesQuery, CrewReviewCommentsQuery, CrewTaskDiffQuery, CrewWatchesQuery,
    CrewWorktreesQuery, DismissCrewAsk, ForkCrewTask, GetCrewInbox, HandInCrewTask, NewCrewMember,
    OpenCrewGoalAnew, RemoveCrewWorktree, SendBackCrewReview, SetCrewAgentChoice, StopCrewJob,
};
use crate::api::codec::{DecodeError, PhoneRequest, parse};
use crate::api::error::ApiError;
use crate::api::limits::{
    CREW_RUNS_BYTES, MAX_CREW_BATCH, MAX_CREW_HANDBOOK_SECTIONS, MAX_CREW_MESSAGE_BYTES,
    MAX_CREW_REASON_BYTES, MAX_CREW_REVIEW_COMMENTS, MAX_CREW_TEMPLATE_CHARS,
    MAX_CREW_TEMPLATE_PARTS,
};

/// No control character but a line break or a tab.
fn plain(field: &str, text: &str) -> Result<(), ApiError> {
    check(
        !text
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\t')),
        field,
    )
}

/// Words that go to a conversation: something in them, at most `most` bytes, plain, and no
/// slash command.
fn words(field: &str, text: &str, most: usize) -> Result<(), ApiError> {
    bytes(field, text, most)?;
    check(!text.trim().is_empty(), field)?;
    plain(field, text)?;
    if text.trim_start().starts_with('/') {
        return Err(ApiError::unsupported("slashCommand"));
    }
    Ok(())
}

/// A note said along with an action: when given, as [`words`].
fn note(field: &str, text: Option<&str>) -> Result<(), ApiError> {
    text.map_or(Ok(()), |text| words(field, text, MAX_CREW_REASON_BYTES))
}

/// A short name the computer gave or offers, such as a model's.
fn choice(field: &str, text: Option<&str>) -> Result<(), ApiError> {
    text.map_or(Ok(()), |text| {
        bytes(field, text, CREW_RUNS_BYTES)?;
        check(!text.trim().is_empty(), field)?;
        plain(field, text)?;
        check(!text.contains(['\n', '\t']), field)
    })
}

fn commit(text: &str) -> bool {
    (7..=64).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_unique<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .all(|(index, item)| !items[..index].contains(item))
}

/// What a member card adds since the second phone version: its spec template and handbook
/// sections.
pub(super) fn card_extras(card: &NewCrewMember) -> Result<(), ApiError> {
    if let Some(parts) = &card.spec_template {
        if parts.len() > MAX_CREW_TEMPLATE_PARTS {
            return Err(ApiError::too_large("specTemplate", MAX_CREW_TEMPLATE_PARTS));
        }
        for part in parts {
            check(
                !part.trim().is_empty() && part.chars().count() <= MAX_CREW_TEMPLATE_CHARS,
                "specTemplate",
            )?;
            plain("specTemplate", part)?;
        }
        check(is_unique(parts), "specTemplate")?;
    }
    if let Some(sections) = &card.handbook_sections {
        if sections.len() > MAX_CREW_HANDBOOK_SECTIONS {
            return Err(ApiError::too_large(
                "handbookSections",
                MAX_CREW_HANDBOOK_SECTIONS,
            ));
        }
        for section in sections {
            line("handbookSections", Some(section))?;
            check(!section.trim().is_empty(), "handbookSections")?;
            plain("handbookSections", section)?;
        }
        check(is_unique(sections), "handbookSections")?;
    }
    Ok(())
}

fn batch(batch: &CrewBatch) -> Result<(), ApiError> {
    key("key", &batch.key)?;
    check(!batch.tasks.is_empty(), "tasks")?;
    if batch.tasks.len() > MAX_CREW_BATCH {
        return Err(ApiError::too_large("tasks", MAX_CREW_BATCH));
    }
    batch.tasks.iter().try_for_each(|id| task(id))?;
    check(is_unique(&batch.tasks), "tasks")?;
    let needs = |text: bool, how: bool, member: bool| {
        check(batch.text.is_some() == text, "text")?;
        check(batch.how.is_some() == how, "how")?;
        check(batch.member.is_some() == member, "member")
    };
    match batch.action {
        CrewBatchAction::Send => {
            needs(true, false, false)?;
            message(
                batch.text.as_deref().unwrap_or_default(),
                &[],
                MAX_CREW_MESSAGE_BYTES,
            )
        }
        CrewBatchAction::Close => {
            needs(false, true, false)?;
            check(
                matches!(
                    batch.how,
                    Some(CrewClosedHow::Accepted | CrewClosedHow::Kept)
                ),
                "how",
            )
        }
        CrewBatchAction::Move => {
            needs(false, false, true)?;
            member("member", batch.member.as_deref().unwrap_or_default())
        }
        CrewBatchAction::Stop
        | CrewBatchAction::First
        | CrewBatchAction::Continue
        | CrewBatchAction::Unknown => needs(false, false, false),
    }
}

reads! {
    GetCrewInbox { get => {
        project(&get.project)?;
        cursor(get.after.as_deref())
    } }
    AnswerCrewAsk { answer => {
        goal(&answer.goal)?;
        key("ask", &answer.ask)?;
        words("answer", &answer.answer, MAX_CREW_MESSAGE_BYTES)
    } }
    DismissCrewAsk { dismiss => {
        goal(&dismiss.goal)?;
        key("ask", &dismiss.ask)
    } }
    ApproveCrewCommand { approve => {
        task(&approve.task)?;
        key("question", &approve.question)?;
        note("note", approve.note.as_deref())
    } }
    CrewDigestQuery { query => {
        project(&query.project)?;
        cursor(query.after.as_deref())
    } }
    CrewReviewCommentsQuery { query => {
        task(&query.task)?;
        cursor(query.after.as_deref())
    } }
    SendBackCrewReview { send => {
        task(&send.task)?;
        if send.comments.len() > MAX_CREW_REVIEW_COMMENTS {
            return Err(ApiError::too_large("comments", MAX_CREW_REVIEW_COMMENTS).into());
        }
        let is_index = |index: &u32| usize::try_from(*index).is_ok_and(|index| index < MAX_CREW_REVIEW_COMMENTS);
        check(send.comments.iter().all(is_index) && is_unique(&send.comments), "comments")?;
        note("note", send.note.as_deref())
    } }
    ForkCrewTask { fork => {
        key("key", &fork.key)?;
        task(&fork.task)?;
        words("direction", &fork.direction, MAX_CREW_MESSAGE_BYTES)?;
        fork.member.as_deref().map_or(Ok(()), |id| member("member", id))
    } }
    CrewBatch { asked => batch(&asked) }
    OpenCrewGoalAnew { open => goal(&open.goal) }
    HandInCrewTask { hand_in => {
        task(&hand_in.task)?;
        check(hand_in.reason.is_none() || hand_in.step == CrewHandInStep::MarkRejected, "reason")?;
        check(hand_in.commit.is_none() || hand_in.step == CrewHandInStep::MarkMerged, "commit")?;
        check(hand_in.commit.as_deref().is_none_or(commit), "commit")?;
        note("reason", hand_in.reason.as_deref())
    } }
    CrewWatchesQuery { query => project(&query.project) }
    CancelCrewWatch { cancel => key("watch", &cancel.watch) }
    CrewJobsQuery { query => {
        project(&query.project)?;
        cursor(query.after.as_deref())
    } }
    StopCrewJob { stop => {
        project(&stop.project)?;
        key("job", &stop.job)
    } }
    CrewMachinesQuery { query => project(&query.project) }
    CrewTaskDiffQuery { query => {
        task(&query.task)?;
        query.file.as_deref().map_or(Ok(()), |file| key("file", file))?;
        check(query.after.is_none() || query.file.is_some(), "after")?;
        cursor(query.after.as_deref())
    } }
    CrewWorktreesQuery { query => {
        project(&query.project)?;
        cursor(query.after.as_deref())
    } }
    RemoveCrewWorktree { remove => {
        project(&remove.project)?;
        key("id", &remove.id)?;
        check(remove.confirm, "confirm")
    } }
    CrewOldWorktreesQuery { query => project(&query.project) }
    CleanCrewOldWorktrees { clean => {
        project(&clean.project)?;
        check(clean.confirm, "confirm")
    } }
    CrewAgentsQuery { query => project(&query.project) }
    SetCrewAgentChoice { set => {
        project(&set.project)?;
        key("agent", &set.agent)?;
        choice("model", set.model.as_deref())?;
        choice("effort", set.effort.as_deref())
    } }
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
