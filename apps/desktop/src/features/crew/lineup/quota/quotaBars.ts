// Usage bars as data: every window a worker's readings name (an account's 5 hours and week, an
// agent's days, weeks, months, model groups and credit pools), how full each is, when it resets,
// how old the reading is and where it came from.
import type { CrewWorker, TeamQuotaReading, TeamQuotaSource, TeamQuotaWindow } from '@/ipc/types';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

/** From this share used a window reads as nearly full (cm-proto's `NEARLY_FULL_*_PERCENT`). */
const NEARLY_FULL_PERCENT: Readonly<Record<TeamQuotaWindow, number>> = {
  five_hour: 90,
  weekly: 95,
};
/** A reading older than this is marked: the member may have used more since. */
export const STALE_AFTER_MS = HOUR;
/** A reset closer than this counts down (「2:14 後恢復」); a later one gives its clock. */
export const COUNTDOWN_UNDER_MS = 12 * HOUR;

/** How long a window is, as its label says it. */
export type WindowSpan =
  | { kind: 'five_hour' | 'day' | 'week' | 'month' | 'credits' }
  | { kind: 'hours' | 'days' | 'minutes'; count: number };

/**
 * A window's length from its minutes, as the daemon's readers name them (`window.rs`). A reading
 * without minutes is a Claude Code window from before lengths were sent, named by its class, or
 * another source's pool of credits.
 */
export function spanOf(
  reading: Pick<TeamQuotaReading, 'minutes' | 'window' | 'source'>,
): WindowSpan {
  const { minutes } = reading;
  if (minutes === undefined || minutes <= 0) {
    if (reading.source === undefined || reading.source === 'claude_code') {
      return { kind: reading.window === 'five_hour' ? 'five_hour' : 'week' };
    }
    return { kind: 'credits' };
  }
  if (minutes >= 290 && minutes <= 310) return { kind: 'five_hour' };
  if (minutes === 1440) return { kind: 'day' };
  if (minutes >= 10_000 && minutes <= 10_160) return { kind: 'week' };
  if (minutes >= 40_320 && minutes <= 44_640) return { kind: 'month' };
  if (minutes % 1440 === 0) return { kind: 'days', count: minutes / 1440 };
  if (minutes % 60 === 0) return { kind: 'hours', count: minutes / 60 };
  return { kind: 'minutes', count: minutes };
}

/** `ok` has room; `warn` is nearly full; `full` is at its limit. */
export type BarTone = 'ok' | 'warn' | 'full';

export interface QuotaBar {
  /** Stable among one member's windows. */
  key: string;
  /** A day or less (`five_hour`), or longer (`weekly`). */
  window: TeamQuotaWindow;
  span: WindowSpan;
  /** The model or group it covers (`Fable`, `Pro`, `Claude/GPT`); null for all usage. */
  name: string | null;
  /** Share used, 0–100; null when only "reached or not" was said, or its window reset since. */
  percent: number | null;
  tone: BarTone;
  /** When the window resets, if said. */
  resetsAt: number | null;
  /** It reset since this reading: how much is used now is not known. */
  hasReset: boolean;
  observedAt: number;
  isStale: boolean;
  source: TeamQuotaSource | null;
}

const clampPercent = (value: number) => Math.round(Math.min(100, Math.max(0, value)));

/** One reading as its bar draws it at `now`. */
export function barOf(reading: TeamQuotaReading, now: number): QuotaBar {
  const span = spanOf(reading);
  const resetsAt = reading.resetsAt ? Date.parse(reading.resetsAt) : Number.NaN;
  const observedAt = Date.parse(reading.observedAt);
  const hasReset = Number.isFinite(resetsAt) && resetsAt <= now;
  const used = reading.usedPercent;
  const isLimited = !hasReset && (reading.isLimited === true || (used ?? 0) >= 100);
  const percent = hasReset
    ? null
    : used === undefined
      ? isLimited
        ? 100
        : null
      : clampPercent(used);
  const tone: BarTone = isLimited
    ? 'full'
    : percent !== null && percent >= NEARLY_FULL_PERCENT[reading.window]
      ? 'warn'
      : 'ok';
  const spanKey = 'count' in span ? `${span.kind}${span.count}` : span.kind;
  return {
    key: reading.name ? `${spanKey}:${reading.name}` : spanKey,
    window: reading.window,
    span,
    name: reading.name ?? null,
    percent,
    tone,
    resetsAt: Number.isFinite(resetsAt) ? resetsAt : null,
    hasReset,
    observedAt: Number.isFinite(observedAt) ? observedAt : now,
    // The daemon also says so when a long limit's source has failed to read since.
    isStale:
      reading.isStale === true ||
      (Number.isFinite(observedAt) && now - observedAt > STALE_AFTER_MS),
    source: reading.source ?? null,
  };
}

/** Every window of a worker, in the daemon's order: unnamed by length, then named ones. */
export function barsOf(
  worker: Pick<CrewWorker, 'windows'> | null | undefined,
  now: number,
): QuotaBar[] {
  const seen = new Set<string>();
  const bars: QuotaBar[] = [];
  for (const reading of worker?.windows ?? []) {
    const bar = barOf(reading, now);
    if (seen.has(bar.key)) continue;
    seen.add(bar.key);
    bars.push(bar);
  }
  return bars;
}

const SEVERITY: Readonly<Record<BarTone, number>> = { full: 2, warn: 1, ok: 0 };

/** The fuller first: a limit reached, then one nearly so, then by the share used. */
function byFullness(a: QuotaBar, b: QuotaBar): number {
  return SEVERITY[b.tone] - SEVERITY[a.tone] || (b.percent ?? -1) - (a.percent ?? -1);
}

const CLASSES: readonly TeamQuotaWindow[] = ['five_hour', 'weekly'];

/** What a member card shows: its short and long window side by side, and any other nearly full. */
export interface CardWindows {
  main: QuotaBar[];
  extra: QuotaBar[];
}

/** Of each kind, the window of all usage, else the fullest of the named ones. */
export function cardWindows(bars: readonly QuotaBar[]): CardWindows {
  const main = CLASSES.flatMap((kind) => {
    const of = bars.filter((bar) => bar.window === kind).toSorted(byFullness);
    const bar = of.find((each) => each.name === null) ?? of[0];
    return bar ? [bar] : [];
  });
  const extra = bars
    .filter((bar) => !main.includes(bar) && bar.tone !== 'ok')
    .toSorted(byFullness)
    .slice(0, 1);
  return { main, extra };
}

/** The windows that matter at a glance: the fullest, and a second one only if it is full too. */
export function cardBars(bars: readonly QuotaBar[]): QuotaBar[] {
  const [first, second] = bars.filter((bar) => !bar.hasReset).toSorted(byFullness);
  if (!first) return [];
  return second && second.tone !== 'ok' ? [first, second] : [first];
}

/** How far away a reset is, for its words. */
export type ResetTiming =
  | { kind: 'passed' }
  | { kind: 'soon' }
  | { kind: 'minutes'; minutes: number }
  | { kind: 'hours'; hours: number; minutes: number }
  | { kind: 'at'; at: number };

export function resetTiming(resetsAt: number, now: number): ResetTiming {
  const left = resetsAt - now;
  if (left <= 0) return { kind: 'passed' };
  if (left < MINUTE) return { kind: 'soon' };
  if (left < HOUR) return { kind: 'minutes', minutes: Math.floor(left / MINUTE) };
  if (left < COUNTDOWN_UNDER_MS) {
    return {
      kind: 'hours',
      hours: Math.floor(left / HOUR),
      minutes: Math.floor((left % HOUR) / MINUTE),
    };
  }
  return { kind: 'at', at: resetsAt };
}
