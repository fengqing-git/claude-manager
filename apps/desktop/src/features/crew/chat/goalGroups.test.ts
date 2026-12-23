import { describe, expect, it } from 'vitest';
import type { CrewCounts, CrewGoal, CrewTask } from '@/ipc/types';
import { asksYou, groupOf, taskParts, yourTasksByGoal } from './goalGroups';

const task = (goal: string, state: CrewTask['state'], next: CrewTask['next']) =>
  ({ goal, state, next }) as CrewTask;

const counts = (patch: Partial<CrewCounts>): CrewCounts => ({
  needsYou: 0,
  working: 0,
  waiting: 0,
  forLead: 0,
  closed: 0,
  landed: 0,
  unlanded: 0,
  unmerged: 0,
  ...patch,
});

const parts = (patch: Partial<ReturnType<typeof taskParts>>) => ({
  landed: 0,
  merged: 0,
  unmerged: 0,
  working: 0,
  forLead: 0,
  needsYou: 0,
  waiting: 0,
  ...patch,
});

describe('how a goal’s tasks stand', () => {
  it('counts the tasks that wait for the person, not every thing that does', () => {
    const yours = yourTasksByGoal([
      task('o1', 'asking', 'you'),
      task('o1', 'waiting', 'you'),
      task('o1', 'working', 'member'),
      task('o1', 'closed', 'nobody'),
      task('o2', 'done', 'you'),
    ]);
    expect([yours.get('o1'), yours.get('o2')]).toEqual([2, 1]);
    // A lineup and a merge to agree to wait for the person as well.
    const goal = { counts: counts({ needsYou: 4, working: 1, closed: 1, landed: 1 }) } as CrewGoal;
    expect(taskParts(goal, 2)).toEqual(parts({ needsYou: 2, working: 1, landed: 1 }));
  });

  it('shows each task once, the closed ones by what their work came to', () => {
    // Two open ones are done and not in the work branch: 駕駛員's to see through, not closed.
    const goal = {
      counts: counts({ forLead: 2, closed: 9, landed: 4, unlanded: 5, unmerged: 2 }),
    } as CrewGoal;
    const split = taskParts(goal, 0);
    expect(split).toEqual(parts({ landed: 4, merged: 3, unmerged: 2, forLead: 2 }));
    expect(Object.values(split).reduce((sum, count) => sum + count, 0)).toBe(11);
  });

  it('is done only once nothing waits for anyone, a task or not', () => {
    const landed = (needsYou: number) =>
      ({
        state: 'idle',
        counts: counts({ needsYou, closed: 2 }),
        landing: { state: 'landed', into: 'main', ahead: 0 },
      }) as CrewGoal;
    expect([groupOf(landed(0), false), groupOf(landed(1), false)]).toEqual(['done', 'running']);
  });

  it('ends with its last task closed where the project hands work in', () => {
    const goal = (patch: Partial<CrewCounts>) =>
      ({ state: 'idle', counts: counts(patch) }) as CrewGoal;
    expect(groupOf(goal({ closed: 2 }), true)).toBe('done');
    expect(groupOf(goal({ closed: 2 }), false)).toBe('running');
    // Not while one is still open, nor before it had any.
    expect(groupOf(goal({ closed: 2, forLead: 1 }), true)).toBe('running');
    expect(groupOf(goal({}), true)).toBe('running');
  });

  it('asks for the person where only they move it on, not where it waits by itself', () => {
    const goal = (patch: Partial<CrewGoal>) =>
      ({ state: 'running', counts: counts({}), ...patch }) as CrewGoal;
    const blocked = { state: 'blocked', into: 'main', ahead: 3, problem: 'dirty' } as const;
    const asking: Partial<CrewGoal>[] = [
      { counts: counts({ needsYou: 1 }) },
      { menuSince: '2026-12-01T08:00:00Z' },
      { landing: blocked },
      { newsWaits: true },
      { state: 'waiting', waiting: { reason: 'claude_not_ready' } },
      { state: 'waiting', waiting: { reason: 'signed_out' } },
      // It would go on by itself, but another lead could take it now with a wider folder.
      { state: 'waiting', waiting: { reason: 'resting', wider: {} as never } },
    ];
    expect(asking.filter((patch) => !asksYou(goal(patch)))).toEqual([]);
    const quiet: Partial<CrewGoal>[] = [
      { counts: counts({ working: 2, waiting: 3, forLead: 1 }) },
      { state: 'waiting' },
      { state: 'waiting', waiting: { reason: 'resting' } },
      { state: 'waiting', waiting: { reason: 'seats_full' } },
      // Its lead's sandbox was busy.
      {
        state: 'waiting',
        waiting: { reason: 'claude_not_ready', why: 'timed_out', until: '2026-12-01T08:00:00Z' },
      },
      // What it waited for before it went on.
      { state: 'running', waiting: { reason: 'claude_not_ready' } },
      { landing: { ...blocked, state: 'open' } },
      // Set aside by the person: nothing asks about it.
      { landing: { ...blocked, dismissed: { problem: 'dirty' } as never } },
    ];
    expect(quiet.filter((patch) => asksYou(goal(patch)))).toEqual([]);
  });
});
