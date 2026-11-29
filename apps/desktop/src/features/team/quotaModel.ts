// What a helper account's Claude usage means for the board (`docs/delegation.md`〈額度與自動調度〉):
// the two windows as meters, whether it takes new tasks, and the tasks waiting for a reset.
import type {
  TeamAccountQuota,
  TeamJob,
  TeamQuotaState,
  TeamQuotaWindow,
  TeamWorkerRest,
} from '@/ipc/types';
import { hasWorker, isWaiting } from './orders/orderModel';

/** The 5-hour window first, as the daemon lists them. */
export const QUOTA_WINDOWS: readonly TeamQuotaWindow[] = ['five_hour', 'weekly'];

/** From this share used an account takes no new tasks (cm-proto's `NEARLY_FULL_*_PERCENT`). */
export const NEARLY_FULL_PERCENT: Readonly<Record<TeamQuotaWindow, number>> = {
  five_hour: 90,
  weekly: 95,
};

export type MeterTone = 'ok' | 'warn' | 'limited';

/** One window as a meter shows it. */
export interface WindowMeter {
  window: TeamQuotaWindow;
  /** 0–100; null when not known: never read, or its window reset since. */
  percent: number | null;
  tone: MeterTone;
  resetsAt: string | null;
}

/** Whether it takes new tasks, and for which window until when. */
export interface QuotaStanding {
  state: TeamQuotaState;
  window?: TeamQuotaWindow;
  until?: string;
}

/** What the app knows of one account's usage once the daemon answered `team.quota`. */
export interface AccountUsage {
  meters: WindowMeter[];
  standing: QuotaStanding;
  /** No window was ever read. */
  isUnread: boolean;
  /** The latest reading, for 「12 分鐘前更新」. */
  readAt: string | null;
}

const passed = (at: string | undefined, now: number) => at !== undefined && Date.parse(at) <= now;

export function windowMeter(
  quota: TeamAccountQuota | undefined,
  window: TeamQuotaWindow,
  now: number,
): WindowMeter {
  const reading = quota?.windows.find((entry) => entry.window === window);
  // A reading whose window reset since no longer says how much is used.
  if (!reading || passed(reading.resetsAt, now)) {
    return { window, percent: null, tone: 'ok', resetsAt: null };
  }
  const used = reading.usedPercent;
  const isLimited = reading.isLimited === true || (used ?? 0) >= 100;
  const percent =
    used === undefined ? (isLimited ? 100 : null) : Math.round(Math.min(100, Math.max(0, used)));
  const tone: MeterTone = isLimited
    ? 'limited'
    : percent !== null && percent >= NEARLY_FULL_PERCENT[window]
      ? 'warn'
      : 'ok';
  return { window, percent, tone, resetsAt: reading.resetsAt ?? null };
}

/**
 * Whether the account takes new tasks: as `team.quota` says while its time has not passed, else
 * as a quota rest says (an older daemon, or the rest heard first).
 */
export function standingOf(
  quota: TeamAccountQuota | undefined,
  rest: TeamWorkerRest | undefined,
  now: number,
): QuotaStanding {
  if (quota && quota.state !== 'available' && !passed(quota.until, now)) {
    return { state: quota.state, window: quota.window, until: quota.until };
  }
  if (rest?.reason === 'quota' && !passed(rest.until, now)) {
    return { state: 'limited', window: rest.window, until: rest.until };
  }
  return { state: 'available' };
}

/** An account's usage, or null while `team.quota` has not answered (or the daemon lacks it). */
export function accountUsage(
  quotas: readonly TeamAccountQuota[] | undefined,
  account: string,
  rest: TeamWorkerRest | undefined,
  now: number,
): AccountUsage | null {
  if (!quotas) return null;
  const quota = quotas.find((entry) => entry.helper === account);
  const readings = quota?.windows ?? [];
  const readAt = readings.reduce<string | null>(
    (latest, entry) =>
      latest === null || Date.parse(entry.observedAt) > Date.parse(latest)
        ? entry.observedAt
        : latest,
    null,
  );
  return {
    meters: QUOTA_WINDOWS.map((window) => windowMeter(quota, window, now)),
    standing: standingOf(quota, rest, now),
    isUnread: readings.length === 0,
    readAt,
  };
}

/** The rest a row still shows itself: a quota rest is the usage line's to tell. */
export function restBesideUsage(
  rest: TeamWorkerRest | undefined,
  usage: AccountUsage | null,
): TeamWorkerRest | undefined {
  return usage && rest?.reason === 'quota' ? undefined : rest;
}

/** Waiting for a usage window to reset, as `waiting.rest: quota` says. */
export function isQuotaWait(job: TeamJob): boolean {
  return (
    isWaiting(job.state) && job.waiting?.reason === 'worker_resting' && job.waiting.rest === 'quota'
  );
}

/**
 * The account a task waits for, by name: its own worker, else the one whose window and reset
 * the wait names; and whether that one only stopped taking new tasks (nearly full).
 */
export function quotaWaitAccount(
  job: TeamJob,
  quotas: readonly TeamAccountQuota[] | undefined,
): { name: string; isNearlyFull: boolean } | null {
  const waiting = job.waiting;
  if (!waiting || !isQuotaWait(job)) return null;
  const until = waiting.until === undefined ? Number.NaN : Date.parse(waiting.until);
  const account = hasWorker(job)
    ? quotas?.find((entry) => entry.helper === job.helper)
    : quotas?.find(
        (entry) =>
          entry.state !== 'available' &&
          entry.window === waiting.window &&
          entry.until !== undefined &&
          Date.parse(entry.until) === until,
      );
  const name = hasWorker(job) && job.helperName ? job.helperName : account?.name;
  if (!name) return null;
  return { name, isNearlyFull: account?.state === 'nearly_full' };
}

/** The tasks waiting for usage to reset, and the earliest of their resets still ahead. */
export function quotaWaits(
  jobs: readonly TeamJob[],
  now: number,
): { count: number; earliest: string | null } {
  let count = 0;
  let earliest: string | null = null;
  for (const job of jobs) {
    if (!isQuotaWait(job)) continue;
    const until = job.waiting?.until;
    // One whose reset passed is about to start: it no longer waits.
    if (until !== undefined && passed(until, now)) continue;
    count += 1;
    if (until !== undefined && (earliest === null || Date.parse(until) < Date.parse(earliest))) {
      earliest = until;
    }
  }
  return { count, earliest };
}
