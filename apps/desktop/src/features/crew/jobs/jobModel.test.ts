import { describe, expect, it } from 'vitest';
import type { CrewJob } from '@/ipc/types';
import { jobLength, jobOutcome, jobProcess, sortJobs } from './jobModel';

const job = (id: string, more: Partial<CrewJob> = {}): CrewJob => ({
  id,
  project: 'g1',
  command: 'sleep 1',
  state: 'running',
  startedAt: '2026-12-05T09:00:00Z',
  ...more,
});

describe('jobs', () => {
  it('puts those running first, then the latest ended', () => {
    const jobs = [
      job('old', { state: 'exited', exitCode: 0, endedAt: '2026-12-05T09:10:00Z' }),
      job('a', { startedAt: '2026-12-05T08:00:00Z' }),
      job('new', { state: 'lost', startedAt: '2026-12-05T09:30:00Z' }),
      job('b'),
    ];
    expect(sortJobs(jobs).map((each) => each.id)).toEqual(['b', 'a', 'new', 'old']);
  });

  it('says how each ended', () => {
    expect(jobOutcome(job('a'))).toBe('running');
    expect(jobOutcome(job('a', { state: 'exited', exitCode: 0 }))).toBe('ended');
    expect(jobOutcome(job('a', { state: 'exited', exitCode: 2 }))).toBe('failed');
    expect(jobOutcome(job('a', { state: 'lost' }))).toBe('lost');
  });

  it('calls one that was stopped so, whatever code that left', () => {
    for (const exitCode of [143, 130, 0, undefined]) {
      expect(jobOutcome(job('a', { state: 'exited', isStopped: true, exitCode }))).toBe('stopped');
    }
  });

  it('measures a run, and knows when it cannot', () => {
    const now = Date.parse('2026-12-05T09:05:00Z');
    expect(jobLength(job('a'), now)).toBe(5 * 60_000);
    expect(jobLength(job('a', { state: 'exited', endedAt: '2026-12-05T09:01:00Z' }), now)).toBe(
      60_000,
    );
    expect(jobLength(job('a', { state: 'lost' }), now)).toBeNull();
  });

  it('tells its process only while that may still run', () => {
    expect(jobProcess(job('a', { pid: 4242 }))).toBe(4242);
    expect(jobProcess(job('a', { state: 'lost', pid: 4242 }))).toBe(4242);
    expect(jobProcess(job('a', { state: 'exited', exitCode: 0, pid: 4242 }))).toBeNull();
    expect(jobProcess(job('a'))).toBeNull();
  });
});
