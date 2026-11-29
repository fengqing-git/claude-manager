import { beforeEach, describe, expect, it } from 'vitest';
import type { TeamJob } from '@/ipc/types';
import {
  arrivals,
  isInSight,
  markSeen,
  seenKey,
  setBoardOpen,
  setCardVisible,
  unseenCount,
  useSeenStore,
} from './seen';

function job(id: string, state: TeamJob['state']): TeamJob {
  return {
    id,
    leader: 'leader',
    number: 1,
    priority: 'normal',
    rank: 0,
    folder: '/Users/me/app',
    helper: 'helper',
    helperName: 'Lucky',
    title: id,
    state,
    branch: '',
    worktree: '',
    createdAt: '2026-11-13T08:00:00Z',
    updatedAt: '2026-11-13T08:00:00Z',
  };
}

beforeEach(() => useSeenStore.setState({ seen: new Set(), visible: {}, isBoardOpen: false }));

describe('knowing without watching', () => {
  it('announces a task that just ended, failed or paused, and nothing it already was', () => {
    const before = new Map<string, TeamJob['state']>([
      ['a', 'working'],
      ['b', 'working'],
      ['c', 'done'],
      ['d', 'working'],
    ]);
    const now = [job('a', 'done'), job('b', 'paused'), job('c', 'done'), job('d', 'cancelled')];
    expect(arrivals(before, now).map((entry) => entry.id)).toEqual(['a', 'b']);
    expect(arrivals(before, [job('new', 'done')])).toEqual([]);
  });

  it('counts endings not looked at yet; a reply that fails again counts again', () => {
    const jobs = [job('a', 'done'), job('b', 'failed'), job('c', 'paused'), job('d', 'cancelled')];
    expect(unseenCount(jobs, new Set())).toBe(2);
    markSeen([jobs[0] as TeamJob]);
    expect(unseenCount(jobs, useSeenStore.getState().seen)).toBe(1);
    expect(useSeenStore.getState().seen.has(seenKey(job('a', 'failed')))).toBe(false);
  });

  it('knows a task is in sight while a card shows it or the board is open', () => {
    setCardVisible('a', true);
    setCardVisible('a', true);
    setCardVisible('a', false);
    expect(isInSight('a')).toBe(true);
    setCardVisible('a', false);
    expect(isInSight('a')).toBe(false);
    setBoardOpen(true);
    expect(isInSight('a')).toBe(true);
  });
});
