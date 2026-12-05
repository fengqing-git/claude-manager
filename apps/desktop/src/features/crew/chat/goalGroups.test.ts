import { describe, expect, it } from 'vitest';
import type { CrewCounts, CrewGoal, CrewTask } from '@/ipc/types';
import { groupOf, taskParts, yourTasksByGoal } from './goalGroups';

const task = (goal: string, state: CrewTask['state'], next: CrewTask['next']) =>
  ({ goal, state, next }) as CrewTask;

const counts = (patch: Partial<CrewCounts>): CrewCounts => ({
  needsYou: 0,
  working: 0,
  waiting: 0,
  forLead: 0,
  closed: 0,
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
    const goal = { counts: counts({ needsYou: 4, working: 1, closed: 1 }) } as CrewGoal;
    expect(taskParts(goal, 2)).toEqual(counts({ needsYou: 2, working: 1, closed: 1 }));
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
});
