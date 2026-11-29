import { describe, expect, it } from 'vitest';
import { goalIds, sampleGoals, sampleRoleJobs } from '@/ipc/mock/teams/samples';
import type { TeamGoal, TeamJob } from '@/ipc/types';
import { goalEntry, groupGoals, stripSegments } from './goalGroups';

const NOW = Date.parse('2026-11-27T14:00:00Z');
const goals = sampleGoals(NOW);
const jobs = sampleRoleJobs(NOW);
const goal = (id: string) => goals.find((one) => one.id === id) as TeamGoal;
const job = (id: string) => jobs.find((one) => one.id === id) as TeamJob;

describe('the goals column’s groups', () => {
  it('puts what moves under 進行中, a finished goal under 已完成', () => {
    const groups = groupGoals(goals, jobs);
    expect(groups.running.map((entry) => entry.goal.id)).toEqual([
      goalIds.roles,
      goalIds.scroll,
      goalIds.signing,
    ]);
    expect(groups.waiting).toEqual([]);
    expect(groups.done.map((entry) => entry.goal.id)).toEqual([goalIds.release]);
  });

  it('counts a goal’s tasks by how they stand', () => {
    const roles = goalEntry(goal(goalIds.roles), jobs);
    expect(roles.counts).toEqual({ done: 0, active: 2, waiting: 2, failed: 0, todo: 3 });
    expect(roles.quotaWait?.id).toBe('tcd02');
  });

  it('puts a goal waiting for its lead under 等待中, and one whose open tasks all wait', () => {
    const waitingLead: TeamGoal = {
      ...goal(goalIds.scroll),
      state: 'waiting_lead',
      waiting: { reason: 'no lead', cause: 'claude_not_ready' },
    };
    const entry = goalEntry(waitingLead, jobs);
    expect(entry.group).toBe('waiting');
    expect(entry.progress.standing.kind).toBe('notReady');

    const stuck = jobs.map((one) =>
      one.id === 'tcd03'
        ? { ...one, state: 'done' as const }
        : one.id === 'tts01'
          ? { ...job('tcd02'), id: 'tts01', place: one.place }
          : one,
    );
    const scroll = goalEntry(goal(goalIds.scroll), stuck);
    expect(scroll.group).toBe('waiting');
    expect(scroll.quotaWait?.id).toBe('tts01');
  });

  it('draws one segment a task, or one a tone once there are too many', () => {
    expect(stripSegments(['done', 'active', 'todo'])).toEqual([
      { tone: 'done', weight: 1 },
      { tone: 'active', weight: 1 },
      { tone: 'todo', weight: 1 },
    ]);
    const many = [...Array(10).fill('done'), ...Array(8).fill('todo')];
    expect(stripSegments(many)).toEqual([
      { tone: 'done', weight: 10 },
      { tone: 'todo', weight: 8 },
    ]);
  });
});
