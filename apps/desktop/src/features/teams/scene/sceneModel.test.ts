import { describe, expect, it } from 'vitest';
import {
  sampleActivity,
  sampleGoals,
  sampleRoleJobs,
  sampleTeams,
  sampleWorkers,
} from '@/ipc/mock/teams/samples';
import type { Team } from '@/ipc/types';
import { minutesSince, sceneRows } from './sceneModel';

const NOW = Date.parse('2026-11-27T14:00:00Z');
const teams = sampleTeams(NOW);
const team = teams[0] as Team;
const jobs = sampleRoleJobs(NOW);
const goals = sampleGoals(NOW);
const led = goals.filter((goal) => goal.state === 'running');

function rows(held: readonly string[] = []) {
  const views = sampleWorkers(teams, jobs, { held: new Set(held), signedOut: new Set() }, NOW, led);
  return sceneRows(team, views, jobs, goals, sampleActivity(NOW));
}

const row = (all: ReturnType<typeof rows>, role: string) => {
  const found = all.find((one) => one.role.id === role);
  if (!found) throw new Error(`no row for ${role}`);
  return found;
};

describe('現場', () => {
  it('has a row for every role in the team’s order, 監工 first with the goals it leads', () => {
    const all = rows();
    expect(all.map((one) => one.role.id)).toEqual(team.roles.map((role) => role.id));
    const lead = row(all, 'lead');
    expect(lead.isLead).toBe(true);
    expect(lead.count).toEqual({ kind: 'leading', goals: 2 });
    expect(lead.chips.map((chip) => [chip.name, chip.state])).toEqual([
      ['Personal', 'working'],
      ['Research', 'idle'],
    ]);
  });

  it('puts those at work first, then the rest in the role’s order, each as it stands', () => {
    const coding = row(rows(), 'coding');
    expect(coding.count).toEqual({ kind: 'work', running: 1, queued: 1 });
    expect(coding.chips.map((chip) => [chip.name, chip.state])).toEqual([
      ['Research', 'working'],
      ['Work', 'resting'],
      ['Client A', 'resting'],
      ['Claude Code（本機）', 'idle'],
    ]);
    expect(coding.chips[1]?.until).toBeDefined();
  });

  it('lists the tasks that run, since when, and the hand-overs under way', () => {
    const coding = row(rows(), 'coding');
    expect(coding.tasks.map((task) => [task.job.id, task.name])).toEqual([['tcd01', 'Research']]);
    expect(minutesSince(coding.tasks[0]?.since ?? '', NOW)).toBe(46);
    expect(coding.handovers).toEqual([{ from: 'Client A', to: 'Research', isPaused: false }]);
  });

  it('says a role has no one in it, and a paused member is paused', () => {
    const all = rows(['agent:a1cx']);
    expect(row(all, 'product').count).toEqual({ kind: 'noMembers' });
    expect(row(all, 'research').chips).toMatchObject([{ name: 'Codex', state: 'paused' }]);
  });

  it('never counts a minute before the start', () => {
    expect(minutesSince(new Date(NOW + 60_000).toISOString(), NOW)).toBe(0);
  });
});
