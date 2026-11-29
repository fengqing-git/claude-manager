import { describe, expect, it } from 'vitest';
import { account, goalIds, sampleGoals, sampleTeams } from '@/ipc/mock/teams/samples';
import type { Team, TeamGoal } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { leadAt, leadChoice } from './leadLine';

const NOW = Date.parse('2026-11-27T14:00:00Z');
const team = sampleTeams(NOW)[0] as Team;

function withLeadMembers(models: Record<string, { model?: string; effort?: string }>): Team {
  return {
    ...team,
    roles: team.roles.map((role) =>
      role.id === 'lead'
        ? {
            ...role,
            members: role.members.map((member) => ({ ...member, ...models[member.name] })),
          }
        : role,
    ),
  };
}

describe('who answers in a goal and on what', () => {
  it('follows the lead role’s model and effort when the member names none', () => {
    const choice = leadChoice(team, account(ids.personal));
    expect(choice.lead?.name).toBe('Personal');
    expect(choice.model).toBe('opus');
    expect(choice.effort).toBe('xhigh');
  });

  it('takes the member’s own model and effort in the role over the role’s', () => {
    const own = withLeadMembers({ Research: { model: 'sonnet', effort: 'max' } });
    expect(leadChoice(own, account(ids.research))).toMatchObject({
      model: 'sonnet',
      effort: 'max',
    });
    // Only what the member names: the rest still follows the role.
    const half = withLeadMembers({ Personal: { effort: 'low' } });
    expect(leadChoice(half, account(ids.personal))).toMatchObject({
      model: 'opus',
      effort: 'low',
    });
  });

  it('names the first account of the role for a goal not started, and reads a bare name', () => {
    expect(leadChoice(team, null).lead?.name).toBe('Personal');
    expect(leadChoice(team, 'Research').lead?.worker).toEqual({ account: ids.research });
    const bare = { ...team, roles: team.roles.map((role) => ({ ...role, model: undefined })) };
    expect(leadChoice(bare, null).model).toBeUndefined();
  });

  it('knows who led a goal at a time, by its lead changes', () => {
    const roles = sampleGoals(NOW).find((goal) => goal.id === goalIds.roles) as TeamGoal;
    const change = Date.parse(roles.leadChanges?.[0]?.at ?? '');
    expect(leadAt(roles, change - 60_000)?.name).toBe('Work');
    expect(leadAt(roles, change + 60_000)?.name).toBe('Personal');
    expect(leadAt(roles, null)?.name).toBe('Personal');
  });
});
