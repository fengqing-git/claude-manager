// Who answers in a goal's conversation and on what: its 監工 member, with the model and reasoning
// effort that member runs in the lead role (its own choice, else the role's), as the composer and
// 監工's lines name them.
import type { Team, TeamGoal, TeamMemberName, TeamRole } from '@/ipc/types';
import { workerKey } from '../model/workers';
import { LEAD_ROLE } from '../roles/roleName';

export interface LeadChoice {
  role: TeamRole | undefined;
  /** The member that runs the goal, or would start a new one. */
  lead: TeamMemberName | null;
  model?: string;
  effort?: string;
}

export function leadRoleOf(team: Team): TeamRole | undefined {
  return team.roles.find((role) => role.id === LEAD_ROLE);
}

/**
 * The goal's lead (or its name, as views from before named it), or for a goal not started the
 * first account of the lead role (only accounts take a conversation over), with what it runs on.
 */
export function leadChoice(
  team: Team,
  lead: TeamMemberName | string | null | undefined,
): LeadChoice {
  const role = leadRoleOf(team);
  const first = role?.members.find((member) => 'account' in member.worker);
  const named =
    typeof lead === 'string'
      ? lead === ''
        ? null
        : (role?.members.find((member) => member.name === lead) ?? {
            worker: { account: '' },
            name: lead,
          })
      : lead;
  const who = named
    ? { worker: named.worker, name: named.name }
    : first
      ? { worker: first.worker, name: first.name }
      : null;
  const key = who ? workerKey(who.worker) : null;
  const member = role?.members.find((one) => workerKey(one.worker) === key);
  const model = member?.model ?? role?.model;
  const effort = member?.effort ?? role?.effort;
  return {
    role,
    lead: who,
    ...(model ? { model } : {}),
    ...(effort ? { effort } : {}),
  };
}

/** Who ran the goal at `at`: the one a later change moved it from, else its lead now. */
export function leadAt(goal: TeamGoal, at: number | null): TeamMemberName | null {
  if (at === null) return goal.lead ?? null;
  const later = (goal.leadChanges ?? []).find((change) => Date.parse(change.at) > at);
  return later?.from ?? goal.lead ?? null;
}
