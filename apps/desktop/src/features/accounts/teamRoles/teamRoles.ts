// Where an account serves in the role-based teams (docs/role-teams.md〈介面〉): the account's own
// pages show only this, never the tasks, so it says how many teams and which roles.
import type { TFunction } from 'i18next';
import { roleName } from '@/features/teams/roles/roleName';
import type { InstanceId, Team } from '@/ipc/types';

export interface AccountRoles {
  /** The teams it is a member of, in the teams' order. */
  teams: readonly Team[];
  /** Its roles' names, each once, team by team in the roles' order. */
  roles: readonly string[];
}

export const NO_ROLES: AccountRoles = { teams: [], roles: [] };

export function accountRoles(
  teams: readonly Team[] | undefined,
  account: InstanceId,
  t: TFunction,
): AccountRoles {
  const found: Team[] = [];
  const names: string[] = [];
  for (const team of teams ?? []) {
    let isMember = false;
    for (const role of team.roles) {
      const isIn = role.members.some(
        (member) => 'account' in member.worker && member.worker.account === account,
      );
      if (!isIn) continue;
      isMember = true;
      const name = roleName(role, t);
      if (name && !names.includes(name)) names.push(name);
    }
    if (isMember) found.push(team);
  }
  return found.length === 0 ? NO_ROLES : { teams: found, roles: names };
}

/** The 協作 page on this account in its first team's members. */
export function memberHref(team: string, account: InstanceId): string {
  const search = new URLSearchParams({ team, tab: 'members', who: `account:${account}` });
  return `/team?${search.toString()}`;
}
