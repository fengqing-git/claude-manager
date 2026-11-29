import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import type { Team, TeamGoal, TeamWorkerView } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { goalsLedBy, leadsHere, memberLine } from './memberLines';

const team = sampleTeams(Date.parse('2026-11-27T10:00:00Z')).find(
  (one) => one.id === teamIds.app,
) as Team;

/** Personal as the daemon shows it: no `goals` of its own, its lead place running no task. */
const personal = {
  worker: { account: ids.personal },
  name: 'Personal',
  kind: 'account',
  state: 'available',
  running: [],
  assignments: [{ team: team.id, role: 'lead', concurrency: 2, running: 0 }],
} as TeamWorkerView;

function goal(id: string, state: TeamGoal['state'], account: string, patch?: Partial<TeamGoal>) {
  return {
    id,
    team: team.id,
    title: id,
    state,
    lead: { worker: { account }, name: 'Lead' },
    createdAt: '2026-11-27T09:00:00Z',
    updatedAt: '2026-11-27T09:00:00Z',
    ...patch,
  } as TeamGoal;
}

describe('a member’s line', () => {
  it('names the goals the daemon says it leads, one by title, more by count', () => {
    const goals = [
      goal('o1role', 'running', ids.personal, { folder: '/p' }),
      goal('o2idle', 'idle', ids.personal, { folder: '/p' }),
      goal('o4else', 'running', ids.research, { folder: '/p' }),
    ];
    const line = (view: TeamWorkerView) =>
      memberLine(
        view,
        team,
        [],
        goals,
        () => '',
        () => '',
        i18n.t,
      ).text;
    // A daemon that names goals' folders lists what each account leads: nothing derived.
    expect(goalsLedBy(personal, goals)).toEqual([]);
    expect(line(personal)).not.toContain('主持');
    const one = { ...personal, leading: [{ team: team.id, goal: 'o2idle' }] };
    expect(goalsLedBy(one, goals).map((led) => led.id)).toEqual(['o2idle']);
    expect(line(one)).toContain('監工 · 主持「o2idle」');
    const two = {
      ...personal,
      leading: [
        { team: team.id, goal: 'o1role' },
        { team: team.id, goal: 'o2idle' },
        { team: 'gElse1', goal: 'o4else' },
      ],
    };
    expect(line(two)).toContain('監工 · 主持 2 個目標');
  });

  it('falls back to the running goals’ leads with a daemon from before those fields', () => {
    const goals = [
      goal('o1role', 'running', ids.personal),
      goal('o2idle', 'idle', ids.personal),
      goal('o3arch', 'running', ids.personal, { isArchived: true }),
      goal('o4else', 'running', ids.research),
    ];
    expect(goalsLedBy(personal, goals).map((one) => one.id)).toEqual(['o1role']);
    expect(leadsHere(personal, goals.slice(1))).toBe(false);
    expect(leadsHere({ ...personal, goals: ['o2idle'] }, goals)).toBe(true);
  });
});
