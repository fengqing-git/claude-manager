import { describe, expect, it } from 'vitest';
import type { CrewTask, CrewTaskState } from '@/ipc/types';
import { BATCH_ACTIONS, takers } from './batch';

function task(state: CrewTaskState): CrewTask {
  return {
    id: state,
    goal: 'o00001',
    project: 'g1cmdv',
    title: state,
    member: 'm3back',
    memberName: '後端',
    worker: { agent: 'a1cx' },
    workerName: 'Codex',
    state,
    next: 'itself',
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    createdAt: '2026-12-01T06:30:00.000Z',
    since: '2026-12-01T06:30:00.000Z',
  };
}

const STATES: CrewTaskState[] = ['working', 'asking', 'waiting', 'done', 'stopped', 'closed'];

describe('what several picked tasks can take', () => {
  it('follows each task’s own buttons', () => {
    const tasks = STATES.map(task);
    const taken = Object.fromEntries(
      BATCH_ACTIONS.map((action) => [action, takers(action, tasks).map((each) => each.id)]),
    );
    expect(taken).toEqual({
      send: ['working', 'asking', 'waiting', 'done', 'stopped'],
      merge: ['done'],
      goOn: ['stopped'],
      first: [],
      move: ['working', 'asking', 'waiting', 'done', 'stopped'],
      close: ['waiting', 'done', 'stopped'],
    });
  });

  it('moves only what waits in line to the front', () => {
    const waiting: CrewTask = { ...task('waiting'), wait: { reason: 'seat', position: 2 } };
    expect(takers('first', [waiting, task('stopped')])).toEqual([waiting]);
  });

  it('keeps a task whose hand-in is on its way as it is', () => {
    const handed: CrewTask = {
      ...task('done'),
      handIn: { state: 'queued', position: 1, at: '2026-12-01T06:30:00.000Z' },
    };
    for (const action of ['send', 'merge', 'move', 'close'] as const) {
      expect(takers(action, [handed])).toEqual([]);
    }
    const turnedDown: CrewTask = {
      ...handed,
      handIn: { state: 'rejected', at: '2026-12-01T06:30:00.000Z' },
    };
    expect(takers('merge', [turnedDown])).toEqual([turnedDown]);
  });

  it('takes one again once it went on after a merged hand-in', () => {
    const at = '2026-12-01T06:30:00.000Z';
    const merged: CrewTask = {
      ...task('done'),
      handIn: { state: 'merged', at },
      settledAt: at,
    };
    expect(takers('merge', [merged])).toEqual([]);
    const again: CrewTask = { ...merged, settledAt: '2026-12-01T09:00:00.000Z' };
    for (const action of ['send', 'merge', 'move', 'close'] as const) {
      expect(takers(action, [again])).toEqual([again]);
    }
  });
});
