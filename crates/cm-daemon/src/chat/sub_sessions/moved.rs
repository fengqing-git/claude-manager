//! A sub-session that is under another conversation than before, or under none, whoever put it
//! there: what the one it was under has yet to hear of it goes to the one it is under now, once,
//! and what was held between the two for the person's word comes free. Seen to as the links
//! change, and again before anything goes into a conversation: a report may have been on its way
//! somewhere else, and of a sub-session that is closed nobody tells.

use std::sync::Arc;

use super::outbox::{self, Parcel};
use super::{SubSessions, delivery, exchanges, family};
use crate::chat::runners::RunnerStatus;
use crate::chat::service::{ChatService, Live};

impl SubSessions {
    /// The links may have `live` under another conversation than when this was last asked. While
    /// that one is not open, what waited already stays with the one it was under, and the report
    /// of the turn under way is kept for it.
    pub(crate) fn moved(&self, service: &Arc<ChatService>, live: &Arc<Live>, now: &RunnerStatus) {
        let instance = live.host.instance;
        let is_under = family::parent_session(service, live, now);
        let from = {
            let mut state = self.lock();
            let Some(followed) = state.followed.get_mut(&live.host.id) else {
                return;
            };
            if followed.under == is_under {
                return;
            }
            std::mem::replace(&mut followed.under, is_under.clone())
        };
        let Some(from) = from else {
            return;
        };
        let from = family::session_now(service, instance, &from);
        let running = |session: &str| family::running(service, instance, session);
        let (before, after) = (running(&from), is_under.as_deref().and_then(running));
        let hosts = [&before, &after].map(|live| live.as_ref().map(|live| &live.host.id));
        if hosts[0].is_some() && hosts[0] == hosts[1] {
            return;
        }
        if let Some(followed) = self.lock().followed.get_mut(&live.host.id) {
            if after.is_some() || is_under.is_none() {
                followed.awaited_by = None;
            } else if before.is_some() && followed.is_at_work {
                followed.awaited_by = Some(from.clone());
            }
        }
        if !family::has_another_under(service, live, now, &from) {
            match &before {
                Some(before) => self.leaves(live, now, before, after.as_ref()),
                None => self.leaves_closed(service, live, now, &from, after.as_ref()),
            }
        }
        tracing::info!(host = %live.host.id, "a sub-session is under another conversation, or none, from now on");
    }

    fn leaves(
        &self,
        live: &Live,
        now: &RunnerStatus,
        before: &Arc<Live>,
        after: Option<&Arc<Live>>,
    ) {
        let turn = self.keep_in_turn();
        let held = exchanges::parted(self, &turn, before, live, now);
        let known = exchanges::Known::of(live);
        let waiting = match after {
            Some(_) => delivery::take_reports_of(self, &turn, before, &family::sub_session_id(now)),
            None => Vec::new(),
        };
        for report in waiting.into_iter().chain(held.report) {
            let is_told = after.is_some_and(|after| {
                exchanges::report_late(self, &turn, after, known, report.clone())
            });
            if !is_told {
                delivery::put(self, &turn, before, Parcel::Report { report });
            }
        }
        for message in held.messages {
            delivery::put(self, &turn, live, message);
        }
    }

    /// The same of one that `former`, which nothing runs in the account, was under. What is kept
    /// of a conversation is that of the account that runs it.
    fn leaves_closed(
        &self,
        service: &ChatService,
        live: &Live,
        now: &RunnerStatus,
        former: &str,
        after: Option<&Arc<Live>>,
    ) {
        let Some(folder) = self.kept_folder() else {
            return;
        };
        let turn = self.keep_in_turn();
        if family::runs_anywhere(service, former) {
            return;
        }
        let held = exchanges::parted_from_closed(&folder, former, live, now);
        let known = exchanges::Known::of(live);
        let kept = outbox::load(&folder, former);
        let id = family::sub_session_id(now);
        let (its, mut left): (Vec<Parcel>, Vec<Parcel>) = kept.iter().cloned().partition(
            |parcel| matches!(parcel, Parcel::Report { report } if report.id == id && after.is_some()),
        );
        let held_report = held.report.map(|report| Parcel::Report { report });
        for parcel in its.into_iter().chain(held_report) {
            let Parcel::Report { report } = &parcel else {
                continue;
            };
            let is_told = after.is_some_and(|after| {
                exchanges::report_late(self, &turn, after, known, report.clone())
            });
            if !is_told {
                outbox::put(&mut left, parcel);
            }
        }
        if left != kept {
            outbox::save(&folder, former, &left);
        }
        for message in held.messages {
            delivery::put(self, &turn, live, message);
        }
    }
}

/// What waits for `live` of sub-sessions that are under another conversation by now goes to that
/// one, where it is open: it stays here else, for somebody to hear.
pub(super) fn hand_on(rules: &SubSessions, service: &ChatService, live: &Arc<Live>) {
    let reported = delivery::reported_to(rules, live);
    if reported.is_empty() {
        return;
    }
    let own = family::children(service, live);
    let session = live.chat().session;
    for id in reported {
        if family::find(&own, &id).is_some() {
            continue;
        }
        let Some((to, child)) = family::under_another(service, live, &id) else {
            continue;
        };
        let is_of_another = match &child {
            Some(child) => {
                let now = child.runner.status().borrow().clone();
                family::has_another_under(service, child, &now, &session)
            }
            None => family::has_copy_under(service, live.host.instance, (&id, &session), &[]),
        };
        if is_of_another {
            continue;
        }
        let turn = rules.keep_in_turn();
        if !delivery::has_room(rules, &turn, &to) {
            continue;
        }
        for report in delivery::take_reports_of(rules, &turn, live, &id) {
            let known = child.as_deref().map_or(
                exchanges::Known {
                    agent: report.agent.unwrap_or(live.host.provider),
                    stand_in: None,
                },
                exchanges::Known::of,
            );
            exchanges::report_late(rules, &turn, &to, known, report);
        }
    }
}
