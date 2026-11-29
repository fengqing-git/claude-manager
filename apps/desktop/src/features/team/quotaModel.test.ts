import { describe, expect, it } from 'vitest';
import type { TeamAccountQuota, TeamJob, TeamQuotaReading, TeamWorkerRest } from '@/ipc/types';
import {
  accountUsage,
  quotaWaitAccount,
  quotaWaits,
  restBesideUsage,
  standingOf,
  windowMeter,
} from './quotaModel';

const NOW = Date.parse('2026-11-21T10:00:00Z');
const at = (minutes: number) => new Date(NOW + minutes * 60_000).toISOString();

const reading = (patch: Partial<TeamQuotaReading>): TeamQuotaReading => ({
  window: 'five_hour',
  resetsAt: at(120),
  observedAt: at(-12),
  ...patch,
});

const quota = (patch: Partial<TeamAccountQuota>): TeamAccountQuota => ({
  helper: 'personal',
  name: 'Personal',
  windows: [],
  state: 'available',
  ...patch,
});

const job = (patch: Partial<TeamJob>): TeamJob => ({
  id: 't1',
  leader: 'work',
  number: 7,
  priority: 'normal',
  rank: 0,
  folder: '/repo',
  helperName: '',
  title: 'Fix it',
  state: 'queued',
  branch: '',
  worktree: '',
  createdAt: at(-60),
  updatedAt: at(-60),
  ...patch,
});

describe('a usage window as a meter', () => {
  it('turns to the warning from where new tasks stop: 90% of 5 hours, 95% of the week', () => {
    const tone = (window: 'five_hour' | 'weekly', usedPercent: number) =>
      windowMeter(quota({ windows: [reading({ window, usedPercent })] }), window, NOW).tone;
    expect(tone('five_hour', 89)).toBe('ok');
    expect(tone('five_hour', 90)).toBe('warn');
    expect(tone('weekly', 94)).toBe('ok');
    expect(tone('weekly', 95)).toBe('warn');
    expect(tone('weekly', 100)).toBe('limited');
  });

  it('reads a reached limit as full, even when no share was said', () => {
    const meter = windowMeter(
      quota({ windows: [reading({ window: 'weekly', isLimited: true })] }),
      'weekly',
      NOW,
    );
    expect(meter).toEqual({ window: 'weekly', percent: 100, tone: 'limited', resetsAt: at(120) });
  });

  it('knows nothing of a window never read, or one that reset since its reading', () => {
    expect(windowMeter(quota({}), 'five_hour', NOW).percent).toBeNull();
    const stale = quota({ windows: [reading({ usedPercent: 97, resetsAt: at(-1) })] });
    expect(windowMeter(stale, 'five_hour', NOW)).toMatchObject({ percent: null, tone: 'ok' });
  });
});

describe('whether an account takes new tasks', () => {
  it('follows the daemon until the time it named passes', () => {
    const limited = quota({ state: 'limited', window: 'weekly', until: at(60) });
    expect(standingOf(limited, undefined, NOW)).toEqual({
      state: 'limited',
      window: 'weekly',
      until: at(60),
    });
    expect(standingOf(limited, undefined, NOW + 61 * 60_000)).toEqual({ state: 'available' });
  });

  it('takes a quota rest heard first, and leaves it to the usage line', () => {
    const rest: TeamWorkerRest = {
      helper: 'personal',
      name: 'Personal',
      until: at(30),
      reason: 'quota',
      window: 'five_hour',
    };
    const usage = accountUsage([quota({})], 'personal', rest, NOW);
    expect(usage?.standing).toEqual({ state: 'limited', window: 'five_hour', until: at(30) });
    expect(usage?.isUnread).toBe(true);
    expect(restBesideUsage(rest, usage)).toBeUndefined();
    // Before the daemon answers, or for start failures, the rest note says it.
    expect(accountUsage(undefined, 'personal', rest, NOW)).toBeNull();
    expect(restBesideUsage(rest, null)).toBe(rest);
    const failing = { ...rest, reason: 'start_failures' as const };
    expect(restBesideUsage(failing, usage)).toBe(failing);
  });

  it('keeps both windows in order and the latest reading', () => {
    const usage = accountUsage(
      [
        quota({
          windows: [
            reading({ usedPercent: 45, observedAt: at(-3) }),
            reading({ window: 'weekly', usedPercent: 62, observedAt: at(-9) }),
          ],
        }),
      ],
      'personal',
      undefined,
      NOW,
    );
    expect(usage?.meters.map((meter) => [meter.window, meter.percent])).toEqual([
      ['five_hour', 45],
      ['weekly', 62],
    ]);
    expect(usage?.readAt).toBe(at(-3));
    expect(usage?.isUnread).toBe(false);
  });
});

describe('tasks waiting for usage', () => {
  const resting = (until: string, patch: Partial<TeamJob> = {}) =>
    job({
      waiting: { reason: 'worker_resting', rest: 'quota', window: 'five_hour', until },
      ...patch,
    });

  it('counts the waits still ahead and finds the earliest', () => {
    const jobs = [
      resting(at(90)),
      resting(at(30), { id: 't2', state: 'changes_requested' }),
      resting(at(-5), { id: 't3' }),
      job({ id: 't4', waiting: { reason: 'workers_busy' } }),
      job({
        id: 't5',
        waiting: { reason: 'worker_resting', rest: 'start_failures', until: at(5) },
      }),
    ];
    expect(quotaWaits(jobs, NOW)).toEqual({ count: 2, earliest: at(30) });
    expect(quotaWaits([jobs[3] as TeamJob], NOW)).toEqual({ count: 0, earliest: null });
  });

  it('names the account waited for, and whether it only takes no new tasks', () => {
    const quotas = [
      quota({ state: 'nearly_full', window: 'five_hour', until: at(30) }),
      quota({
        helper: 'research',
        name: 'Research',
        state: 'limited',
        window: 'weekly',
        until: at(3 * 24 * 60),
      }),
    ];
    expect(quotaWaitAccount(resting(at(30)), quotas)).toEqual({
      name: 'Personal',
      isNearlyFull: true,
    });
    const weekly = job({
      helper: 'research',
      helperName: 'Research',
      waiting: { reason: 'worker_resting', rest: 'quota', window: 'weekly', until: at(4320) },
    });
    expect(quotaWaitAccount(weekly, quotas)).toEqual({ name: 'Research', isNearlyFull: false });
    expect(quotaWaitAccount(resting(at(45)), quotas)).toBeNull();
  });
});
