// A role's members as 陣容 keeps them: who they are, the order the scheduler hands over
// in, each assignment's own concurrency and settings, and its usage (docs/role-teams.md).
import { NEARLY_FULL_PERCENT } from '@/features/team/quotaModel';
import type {
  TeamMember,
  TeamMemberRef,
  TeamMemberSetting,
  TeamQuotaWindow,
  TeamWorkerView,
} from '@/ipc/types';

/** The daemon's bounds on one assignment's concurrency (`MAX_MEMBER_CONCURRENCY`). */
export const MIN_CONCURRENCY = 1;
export const MAX_CONCURRENCY = 1024;

/** `account:<uuid>` or `agent:<id>`: one worker, in every team and role. */
export function workerKey(worker: TeamMemberRef): string {
  return 'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;
}

/** The whole list `teams.setMembers` keeps; each member's own model and effort go along. */
export function settingsOf(members: readonly TeamMember[]): TeamMemberSetting[] {
  return members.map(({ worker, concurrency, model, effort }) => ({
    worker,
    concurrency,
    ...(model ? { model } : {}),
    ...(effort ? { effort } : {}),
  }));
}

export function clampConcurrency(value: number): number {
  if (!Number.isFinite(value)) return MIN_CONCURRENCY;
  return Math.min(MAX_CONCURRENCY, Math.max(MIN_CONCURRENCY, Math.round(value)));
}

/** `list` with the item at `from` taken out and put back at `to`. */
export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  const [item] = next.splice(from, 1);
  if (item === undefined) return next;
  next.splice(Math.max(0, Math.min(next.length, to)), 0, item);
  return next;
}

export type MeterTone = 'ok' | 'warn' | 'limited';

export interface QuotaMeterValue {
  window: TeamQuotaWindow;
  /** 0–100; null when never read, or its window reset since. */
  percent: number | null;
  tone: MeterTone;
}

/** One usage window of a member, as its bar shows it; agents have none. */
export function quotaOf(
  view: TeamWorkerView | undefined,
  window: TeamQuotaWindow,
  now: number,
): QuotaMeterValue {
  const reading = view?.windows?.find((entry) => entry.window === window);
  const isStale = reading?.resetsAt !== undefined && Date.parse(reading.resetsAt) <= now;
  if (!reading || isStale) return { window, percent: null, tone: 'ok' };
  const used = reading.usedPercent;
  const isLimited = reading.isLimited === true || (used ?? 0) >= 100;
  const percent =
    used === undefined ? (isLimited ? 100 : null) : Math.round(Math.min(100, Math.max(0, used)));
  const tone: MeterTone = isLimited
    ? 'limited'
    : percent !== null && percent >= NEARLY_FULL_PERCENT[window]
      ? 'warn'
      : 'ok';
  return { window, percent, tone };
}

const DAY_MS = 24 * 60 * 60 * 1000;

/**
 * When a member is back, as briefly as the table has room for: 「18:40」 today, 「週一 08:00」
 * within the week, else the date.
 */
export function shortTime(at: string, now: number, locale: string): string {
  const when = new Date(at);
  const clock = { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } as const;
  if (when.toDateString() === new Date(now).toDateString()) {
    return new Intl.DateTimeFormat(locale, clock).format(when);
  }
  const isThisWeek = when.getTime() - now < 6 * DAY_MS && when.getTime() > now;
  return new Intl.DateTimeFormat(
    locale,
    isThisWeek ? { weekday: 'short', ...clock } : { month: 'numeric', day: 'numeric', ...clock },
  ).format(when);
}
