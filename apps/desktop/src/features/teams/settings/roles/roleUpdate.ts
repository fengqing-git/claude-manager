import type { TeamRole, UpdateTeamRole } from '@/ipc/types';

/** `teams.updateRole` takes the whole role: what it is now, with `patch` over it. */
export function roleUpdate(
  team: string,
  role: TeamRole,
  patch: Partial<Omit<UpdateTeamRole, 'team' | 'role'>>,
): UpdateTeamRole {
  return {
    team,
    role: role.id,
    name: role.name,
    duty: role.duty,
    avatar: role.avatar,
    model: role.model,
    effort: role.effort,
    rules: role.rules,
    ...patch,
  };
}
