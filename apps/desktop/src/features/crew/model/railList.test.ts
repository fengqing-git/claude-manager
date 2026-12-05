import { describe, expect, it } from 'vitest';
import type { CrewTask } from '@/ipc/types';
import { railOf } from './rail';
import { entriesOf, GROUP_PAGE, orderOf, placeIn } from './railList';

function task(id: string, patch: Partial<CrewTask> = {}): CrewTask {
  return {
    id,
    goal: 'o00001',
    project: 'g1cmdv',
    title: id,
    member: 'm3back',
    memberName: '後端',
    worker: { agent: 'a1cx' },
    workerName: 'Codex',
    state: 'waiting',
    next: 'itself',
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    createdAt: '2026-12-01T06:30:00.000Z',
    since: '2026-12-01T06:30:00.000Z',
    wait: { reason: 'paused' },
    ...patch,
  };
}

const state = (open: string[], folds: string[] = [], limits: Record<string, number> = {}) => ({
  isOpen: (group: { key: string }) => open.includes(group.key),
  openFolds: new Set(folds),
  limits,
});

const { groups } = railOf([task('w1', { state: 'working' }), task('p1'), task('p2'), task('p3')], {
  goal: null,
  member: null,
});
const FOLD = 'fold:status:waiting:paused';

describe('the rail’s list', () => {
  it('draws a folded group as its heading alone', () => {
    const entries = entriesOf(groups, state([]));
    expect(entries.map((entry) => entry.key)).toEqual([
      'head:status:working',
      'head:status:waiting',
    ]);
    expect(orderOf(entries)).toEqual([]);
  });

  it('draws an open group’s rows, a shared row’s tasks once it opens', () => {
    const closed = entriesOf(groups, state(['status:working', 'status:waiting']));
    expect(closed.map((entry) => entry.key)).toEqual([
      'head:status:working',
      'w1',
      'head:status:waiting',
      FOLD,
    ]);
    // A closed shared row stands for its tasks.
    expect(orderOf(closed)).toEqual(['w1', 'p1', 'p2', 'p3']);
    const opened = entriesOf(groups, state(['status:waiting'], [FOLD]));
    expect(opened.map((entry) => entry.key)).toEqual([
      'head:status:working',
      'head:status:waiting',
      FOLD,
      'p1',
      'p2',
      'p3',
    ]);
    expect(orderOf(opened)).toEqual(['p1', 'p2', 'p3']);
  });

  it('pages a long group', () => {
    const many = Array.from({ length: GROUP_PAGE + 5 }, (_, index) =>
      task(`t${String(index).padStart(2, '0')}`, { state: 'working' }),
    );
    const long = railOf(many, { goal: null, member: null }).groups;
    const entries = entriesOf(long, state(['status:working']));
    expect(entries).toHaveLength(1 + GROUP_PAGE + 1);
    expect(entries.at(-1)).toMatchObject({ kind: 'more', left: 5 });
    const more = entriesOf(long, state(['status:working'], [], { 'status:working': 80 }));
    expect(more).toHaveLength(1 + GROUP_PAGE + 5);
  });

  it('finds where a task stands, shared rows included', () => {
    expect(placeIn(groups, 'w1')).toEqual({ group: 'status:working', index: 0, fold: undefined });
    expect(placeIn(groups, 'p2')).toEqual({ group: 'status:waiting', index: 0, fold: FOLD });
    expect(placeIn(groups, 'nope')).toBeNull();
  });
});
