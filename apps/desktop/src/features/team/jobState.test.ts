import { describe, expect, it } from 'vitest';
import type { TeamJob } from '@/ipc/types';
import { elapsedMs } from './jobState';

const base: TeamJob = {
  id: 'taaaa',
  leader: 'l',
  number: 1,
  priority: 'normal',
  rank: 0,
  folder: '/Users/me/app',
  helper: 'h',
  helperName: 'Lucky',
  title: 't',
  state: 'done',
  branch: 'b',
  worktree: 'w',
  createdAt: '2026-11-13T08:00:00Z',
  updatedAt: '2026-11-13T09:02:00Z',
};
const minutes = (ms: number) => ms / 60_000;
const now = Date.parse('2026-11-13T09:10:00Z');

describe('how long a task took', () => {
  it('times the latest run, so a reply starts the clock again', () => {
    const replied = {
      ...base,
      state: 'working' as const,
      runStartedAt: '2026-11-13T09:05:00Z',
    };
    expect(minutes(elapsedMs(replied, now))).toBe(5);
  });

  it('stops at the end of the run, whatever happens to the task afterwards', () => {
    const cleaned = {
      ...base,
      runStartedAt: '2026-11-13T08:00:00Z',
      runEndedAt: '2026-11-13T08:12:00Z',
      cleaned: true,
    };
    expect(minutes(elapsedMs(cleaned, now))).toBe(12);
    expect(minutes(elapsedMs({ ...cleaned, state: 'paused' }, now))).toBe(12);
  });

  it('falls back to the task’s own times when runs were not timed', () => {
    expect(minutes(elapsedMs(base, now))).toBe(62);
    expect(minutes(elapsedMs({ ...base, state: 'working' }, now))).toBe(70);
  });
});
