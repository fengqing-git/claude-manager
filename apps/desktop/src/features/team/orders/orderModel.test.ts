import { describe, expect, it } from 'vitest';
import type { HostAgent, TeamJob } from '@/ipc/types';
import {
  blockersOf,
  compareQueue,
  involves,
  movedLocally,
  placeInQueue,
  roundOf,
  stepTarget,
  taskNumber,
} from './orderModel';

function task(id: string, patch: Partial<TeamJob> = {}): TeamJob {
  return {
    id,
    leader: 'work',
    number: 1,
    priority: 'normal',
    rank: 0,
    folder: '/Users/me/app',
    helperName: '',
    title: id,
    state: 'queued',
    branch: '',
    worktree: '',
    createdAt: '2026-11-17T08:00:00Z',
    updatedAt: '2026-11-17T08:00:00Z',
    ...patch,
  };
}

const ids = (jobs: readonly TeamJob[]) => jobs.map((job) => job.id);

describe('a work order', () => {
  it('shows its number with four digits', () => {
    expect(taskNumber(task('t1', { number: 12 }))).toBe('T-0012');
    expect(taskNumber(task('t1', { number: 12345 }))).toBe('T-12345');
  });

  it('is on round one until it is sent back', () => {
    expect(roundOf(task('t1'))).toBe(1);
    expect(roundOf(task('t1', { round: 2 }))).toBe(3);
  });

  it('queues by priority, then its place, then its age', () => {
    const queue = [
      task('low', { priority: 'low' }),
      task('later', { rank: 2 }),
      task('urgent', { priority: 'urgent', rank: 9 }),
      task('sooner', { rank: 1 }),
      task('older', { rank: 1, createdAt: '2026-11-17T07:00:00Z' }),
    ].sort(compareQueue);
    expect(ids(queue)).toEqual(['urgent', 'older', 'sooner', 'later', 'low']);
  });

  it('waits on what the daemon names, else on its own tasks not done yet', () => {
    const all = new Map(
      [task('a', { state: 'done' }), task('b', { state: 'review' }), task('c')].map((job) => [
        job.id,
        job,
      ]),
    );
    expect(ids(blockersOf(task('x', { dependsOn: ['a', 'b'] }), all))).toEqual(['b']);
    const told = task('x', {
      dependsOn: ['a', 'b'],
      waiting: { reason: 'dependencies', jobs: ['c'] },
    });
    expect(ids(blockersOf(told, all))).toEqual(['c']);
  });

  it('belongs to whoever works on it, is named in it, or is of a kind it names', () => {
    const codex = { id: 'a1', kind: 'codex' } as HostAgent;
    const agents = [codex];
    expect(involves(task('t', { helper: 'lucky', state: 'working' }), 'lucky', agents)).toBe(true);
    expect(involves(task('t', { eligibility: { accounts: ['lucky'] } }), 'lucky', agents)).toBe(
      true,
    );
    expect(involves(task('t', { eligibility: { kinds: ['account'] } }), 'lucky', agents)).toBe(
      true,
    );
    expect(involves(task('t', { eligibility: { kinds: ['codex'] } }), 'agent:a1', agents)).toBe(
      true,
    );
    expect(involves(task('t', { eligibility: { kinds: ['codex'] } }), 'lucky', agents)).toBe(false);
    expect(involves(task('t'), 'lucky', agents)).toBe(false);
  });
});

describe('moving a task in the queue', () => {
  const queue = [
    task('u1', { priority: 'urgent', rank: 1 }),
    task('h1', { priority: 'high', rank: 1 }),
    task('h2', { priority: 'high', rank: 2 }),
    task('n1', { priority: 'normal', rank: 1 }),
    task('n2', { priority: 'normal', rank: 2 }),
  ];

  it('keeps its priority among its own, and goes before the one below', () => {
    expect(placeInQueue(queue, 'h2', 1)).toEqual({ priority: 'high', before: 'h1', position: 2 });
  });

  it('takes the priority of the level it lands among', () => {
    expect(placeInQueue(queue, 'n2', 2)).toEqual({ priority: 'high', before: 'h2', position: 3 });
    expect(placeInQueue(queue, 'h1', 0)).toEqual({ priority: 'urgent', before: 'u1', position: 1 });
    expect(placeInQueue(queue, 'h1', 5)).toEqual({
      priority: 'normal',
      before: undefined,
      position: 5,
    });
  });

  it('does nothing when dropped where it was', () => {
    expect(placeInQueue(queue, 'h1', 1)).toBeNull();
    expect(placeInQueue(queue, 'h1', 2)).toBeNull();
  });

  it('steps past the next task of its own main account', () => {
    const mixed = [...queue.slice(0, 2), task('other', { leader: 'client' }), ...queue.slice(2)];
    expect(stepTarget(mixed, 'h2', -1)).toBe(1);
    expect(stepTarget(mixed, 'h1', 1)).toBe(4);
    expect(stepTarget(mixed, 'u1', -1)).toBeNull();
    expect(stepTarget(mixed, 'n2', 1)).toBeNull();
  });

  it('lands between its new neighbors before the daemon answers', () => {
    const ranked = [
      task('a', { rank: 1024 }),
      task('b', { rank: 2048 }),
      task('c', { rank: 3072 }),
    ];
    const moved = movedLocally(ranked, 'c', 'normal', 'b');
    expect(ids([...moved].sort(compareQueue))).toEqual(['a', 'c', 'b']);
    const last = movedLocally(ranked, 'a', 'normal', undefined);
    expect(ids([...last].sort(compareQueue))).toEqual(['b', 'c', 'a']);
  });
});
