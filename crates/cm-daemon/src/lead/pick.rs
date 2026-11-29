//! Who runs a goal's main conversation: the account of the team's 監工 role that ran it last,
//! else the first in the members' order, that can take it now; after a switch, the next one
//! after the member that could not go on (wrapping round). Only accounts can be 監工, since the
//! conversation must go on in the same session. One cannot take it while it is gone, paused
//! (暫停這位成員), signed out, kept away after a limit, at its limit as the usage readings say,
//! already runs as many main conversations as its assignment's concurrency, or cannot be given
//! the goal's folder (one that does not have it yet is given it as it takes the goal). The
//! member chosen is the goal's at once ([`super::Leads::claim`]): two goals starting together
//! never both take one member's last place.

use cm_model::InstanceId;
use cm_proto::{LEAD_ROLE, Team, TeamGoalWaitCause, TeamGoalWaiting, TeamMemberRef};
use jiff::Timestamp;

use super::Slot;
use super::goals::named;
use crate::daemon::Daemon;

/// A 監工 member that can take the goal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Member {
    pub(super) id: InstanceId,
    pub(super) name: String,
}

pub(super) enum Choice {
    Take(Member),
    Wait(TeamGoalWaiting),
}

/// Where the members are tried from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    First,
    /// The member that ran it last, then the others in order.
    From(InstanceId),
    /// The member after the one it leaves, which comes last.
    After(InstanceId),
}

/// What the goal needs of its lead.
pub(super) struct Wanted<'a> {
    pub(super) team: &'a Team,
    pub(super) folder: &'a str,
    /// The folder is still one of the team's, so it may be given to a lead.
    pub(super) may_share: bool,
}

/// Why one member cannot take it now, and until when if that is known.
struct Blocked {
    until: Option<Timestamp>,
    reason: String,
    cause: Option<TeamGoalWaitCause>,
}

impl Blocked {
    fn because(reason: &str) -> Self {
        Self {
            until: None,
            reason: reason.to_owned(),
            cause: None,
        }
    }
}

/// The lead role's account members in the order to try.
fn in_order(team: &Team, order: Order) -> Vec<(Member, u32)> {
    let members: Vec<(Member, u32)> = team
        .roles
        .iter()
        .find(|role| role.id == LEAD_ROLE)
        .map(|role| {
            role.members
                .iter()
                .filter_map(|member| match member.worker {
                    TeamMemberRef::Account(id) => Some((
                        Member {
                            id,
                            name: member.name.clone(),
                        },
                        member.concurrency,
                    )),
                    TeamMemberRef::Agent(_) => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let at = |id: InstanceId| members.iter().position(|(member, _)| member.id == id);
    match order {
        Order::After(after) => match at(after) {
            Some(at) => members[at + 1..]
                .iter()
                .chain(&members[..=at])
                .cloned()
                .collect(),
            None => members,
        },
        Order::From(from) => match at(from) {
            Some(at) => members[at..]
                .iter()
                .take(1)
                .chain(members[..at].iter())
                .chain(members[at + 1..].iter())
                .cloned()
                .collect(),
            None => members,
        },
        Order::First => members,
    }
}

/// Who takes `slot`'s goal now, trying the members in `order`; the one chosen is the goal's.
pub(super) async fn choose(
    daemon: &Daemon,
    slot: &Slot,
    wanted: &Wanted<'_>,
    order: Order,
) -> Choice {
    let members = in_order(wanted.team, order);
    if members.is_empty() {
        return Choice::Wait(TeamGoalWaiting {
            worker: None,
            until: None,
            reason: "the team has no account in its lead role".to_owned(),
            cause: None,
        });
    }
    let held = crate::teams::data::holds(&daemon.store)
        .await
        .unwrap_or_default();
    let now = Timestamp::now();
    let mut first: Option<(Member, Blocked)> = None;
    for (member, concurrency) in members {
        let blocked = match blocked(daemon, &member, &held, wanted, now).await {
            None if daemon.leads.claim(slot, &member, concurrency) => {
                return Choice::Take(member);
            }
            None => Blocked::because("runs as many main conversations as it may"),
            Some(blocked) => blocked,
        };
        let is_sooner = match (&first, blocked.until) {
            (None, _) => true,
            (Some((_, earlier)), Some(until)) => earlier.until.is_none_or(|at| until < at),
            (Some(_), None) => false,
        };
        if is_sooner {
            first = Some((member, blocked));
        }
    }
    let (member, blocked) = first.expect("a member was looked at");
    Choice::Wait(TeamGoalWaiting {
        worker: Some(named(member.id, member.name.clone())),
        until: blocked.until,
        reason: format!(
            "no lead member can take it now; {} {}",
            member.name, blocked.reason
        ),
        cause: blocked.cause,
    })
}

async fn blocked(
    daemon: &Daemon,
    member: &Member,
    held: &[TeamMemberRef],
    wanted: &Wanted<'_>,
    now: Timestamp,
) -> Option<Blocked> {
    let Some(handle) = daemon.instances.get(member.id) else {
        return Some(Blocked::because("is gone"));
    };
    if held.contains(&TeamMemberRef::Account(member.id)) {
        return Some(Blocked::because("is paused"));
    }
    if handle.with_status(|status| status.sign_in_ended) {
        return Some(Blocked::because("is signed out of Claude Code"));
    }
    if let Some(away) = daemon.leads.book.away(member.id, now) {
        return Some(Blocked {
            until: Some(away.until),
            ..Blocked::because("reached a limit or could not go on")
        });
    }
    if let Some(limited) = daemon
        .team
        .usage_of(member.id, now)
        .into_iter()
        .filter(|window| window.is_limited && window.limited_until > now)
        .map(|window| window.limited_until)
        .max()
    {
        return Some(Blocked {
            until: Some(limited),
            ..Blocked::because("is at its usage limit")
        });
    }
    match super::share::access(daemon, member.id, wanted.folder, wanted.may_share).await {
        super::share::Access::Writable | super::share::Access::Shareable => None,
        super::share::Access::Refused(why) => Some(Blocked {
            until: None,
            reason: format!("cannot be given the goal's folder: {why}"),
            cause: Some(TeamGoalWaitCause::FolderNotShared),
        }),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{TeamMember, TeamRole, TeamRolePreset, TeamRules};

    use super::*;

    fn team(members: &[(TeamMemberRef, &str)]) -> Team {
        Team {
            id: "gabc12".into(),
            name: Some("App".into()),
            from_account: None,
            folders: Vec::new(),
            rules: TeamRules::default(),
            factory_running: true,
            roles: vec![TeamRole {
                id: LEAD_ROLE.into(),
                preset: Some(TeamRolePreset::Lead),
                name: None,
                duty: None,
                avatar: TeamRolePreset::Lead.default_avatar(),
                model: None,
                effort: None,
                rules: Default::default(),
                kinds: Vec::new(),
                has_own_kinds: false,
                members: members
                    .iter()
                    .map(|(worker, name)| TeamMember {
                        worker: worker.clone(),
                        name: (*name).into(),
                        concurrency: 2,
                        running: 0,
                        model: None,
                        effort: None,
                    })
                    .collect(),
            }],
            dispatch: Default::default(),
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    fn names(members: Vec<(Member, u32)>) -> Vec<String> {
        members.into_iter().map(|(member, _)| member.name).collect()
    }

    #[test]
    fn tries_accounts_in_order_and_after_a_switch_the_next_one_round() {
        let (work, personal, third) = (
            InstanceId::generate(),
            InstanceId::generate(),
            InstanceId::generate(),
        );
        let team = team(&[
            (TeamMemberRef::Account(work), "Work"),
            (TeamMemberRef::Agent("codex".into()), "Codex"),
            (TeamMemberRef::Account(personal), "Personal"),
            (TeamMemberRef::Account(third), "Third"),
        ]);
        assert_eq!(
            names(in_order(&team, Order::First)),
            ["Work", "Personal", "Third"]
        );
        assert_eq!(
            names(in_order(&team, Order::After(personal))),
            ["Third", "Work", "Personal"]
        );
        assert_eq!(
            names(in_order(&team, Order::After(InstanceId::generate()))),
            ["Work", "Personal", "Third"],
            "one no longer there starts from the first"
        );
        assert_eq!(
            names(in_order(&team, Order::From(personal))),
            ["Personal", "Work", "Third"],
            "the lead that ran it goes on with it"
        );
    }
}
