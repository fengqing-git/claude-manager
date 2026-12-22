//! One spec handed to two or three members at once (variants): each does it on a branch of its
//! own; once all are settled the lead compares them and merges one.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewTask, CrewVariant, CrewWorkspace, MAX_CREW_VARIANTS, MIN_CREW_VARIANTS,
};

use super::By;
use super::NewTask;
use super::variants::group_key;
use crate::crew::directory::validate::invalid;
use crate::crew::{Crew, ids};

impl Crew {
    pub(super) async fn fan_out(
        self: &Arc<Self>,
        goal: &str,
        new: NewTask,
        spec: &str,
    ) -> Result<CrewTask, ApiError> {
        check_alike(&new)?;
        let members = self.distinct_members(goal, &new.members)?;
        let group = self.new_group()?;
        let of = u32::try_from(members.len()).unwrap_or(u32::MAX);
        let mut drafts = Vec::with_capacity(members.len());
        for (index, member) in (1..).zip(members) {
            let one = NewTask {
                member,
                members: Vec::new(),
                ..new.clone()
            };
            let mut draft = self.draft(goal, one, spec).await?;
            draft.task.variant = Some(CrewVariant {
                group: group.clone(),
                index,
                of,
            });
            if drafts
                .iter()
                .any(|other: &super::hand_out::Draft| other.task.id == draft.task.id)
            {
                return Err(ApiError::internal("could not make an id"));
            }
            drafts.push(draft);
        }
        let ids: Vec<String> = drafts.iter().map(|draft| draft.task.id.clone()).collect();
        if let Some((first, rest)) = drafts.split_first_mut() {
            let others: Vec<String> = ids
                .iter()
                .skip(1)
                .zip(2..)
                .map(|(id, index)| format!("{id} (variant {index} of {of})"))
                .collect();
            first.warnings.push(format!(
                "it is variant 1 of {of}; the same spec also went to {}: once all are settled, \
                 compare them, merge one and close the others as kept",
                others.join(" and ")
            ));
            // The first alone is answered with, so it says what there is to say of the others.
            for other in rest {
                for warning in std::mem::take(&mut other.warnings) {
                    if !first.warnings.contains(&warning) {
                        first.warnings.push(format!("{}: {warning}", other.task.id));
                    }
                }
            }
        }
        let (key, listed) = (group_key(&group), ids.join(","));
        self.store
            .call(move |store| store.set_crew_mark(&key, &listed))
            .await?;
        self.add(drafts, &By::Lead).await?;
        let first = ids
            .first()
            .ok_or_else(|| ApiError::internal("no task was made"))?;
        self.task_view(first).await
    }

    /// The ids of the cards named, which must be different ones.
    fn distinct_members(&self, goal: &str, named: &[String]) -> Result<Vec<String>, ApiError> {
        if !(MIN_CREW_VARIANTS..=MAX_CREW_VARIANTS).contains(&named.len()) {
            return Err(invalid(
                "members",
                "count",
                format!("members names {MIN_CREW_VARIANTS} to {MAX_CREW_VARIANTS} members"),
            ));
        }
        let state = self.state();
        let project = state
            .goals
            .get(goal)
            .and_then(|found| state.project(&found.project))
            .ok_or_else(|| crate::crew::goals::goal_not_found(goal))?;
        let mut cards: Vec<String> = Vec::with_capacity(named.len());
        for name in named {
            // One that names no card is refused as `member` is, with the names there are.
            let card = project
                .member_named(name)
                .map_or_else(|| name.clone(), |member| member.id.clone());
            if cards.contains(&card) {
                return Err(invalid(
                    "members",
                    "repeated",
                    "members must name different members",
                ));
            }
            cards.push(card);
        }
        Ok(cards)
    }

    fn new_group(&self) -> Result<String, ApiError> {
        let state = self.state();
        ids::short(b'v', |id| {
            state
                .tasks
                .values()
                .any(|task| task.variant.as_ref().is_some_and(|one| one.group == id))
        })
    }
}

/// Variants differ in their member alone.
fn check_alike(new: &NewTask) -> Result<(), ApiError> {
    let refused = |reason, words: &str| Err(invalid("members", reason, words.to_owned()));
    if !new.member.trim().is_empty() {
        return refused("both", "name either member or members");
    }
    if new.review_of.is_some() {
        return refused("review", "a review is one task: name one member");
    }
    if new.workspace == Some(CrewWorkspace::Goal) {
        return refused(
            "workspace",
            "each variant needs a branch of its own: leave workspace out",
        );
    }
    if new.model.is_some() || new.effort.is_some() || new.tier.is_some() {
        return refused(
            "overrides",
            "variants run as their cards say: leave model, effort and tier out",
        );
    }
    Ok(())
}
