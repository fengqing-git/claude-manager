// What the dashboard says of the numbers its command prints (docs/crew.md): the days a trend
// spans, how a number moved since yesterday, how it is written, and what went wrong.
import type { TFunction } from 'i18next';
import type {
  CrewDashboard,
  CrewDashboardProblem,
  CrewMetric,
  CrewMetricBetter,
  CrewMetricFault,
} from '@/ipc/types';

/** The days a trend spans, as the daemon keeps them. */
export const METRIC_DAYS = 30;

/** From here on a number is written short: 12.5K, 1.2萬. */
const COMPACT_FROM = 10_000;

/** Units written right after the number, without a space. */
const TIGHT_UNIT = /^[%‰°′″]/u;

const pad = (value: number) => String(value).padStart(2, '0');

/** A moment's day on this computer's clock, as the daemon writes days: `2026-12-07`. */
export function localDay(at: number | Date): string {
  const date = new Date(at);
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Midnight of a `2026-12-07` day, on this computer's clock. */
export function dateOfDay(day: string): Date {
  const [year = 1970, month = 1, date = 1] = day.split('-').map(Number);
  return new Date(year, month - 1, date);
}

/** The day `by` days after `day`; before it when `by` is negative. */
export function shiftDay(day: string, by: number): string {
  const date = dateOfDay(day);
  return localDay(new Date(date.getFullYear(), date.getMonth(), date.getDate() + by));
}

const DAY_STYLES = {
  short: { month: 'numeric', day: 'numeric' },
  long: { month: 'short', day: 'numeric', weekday: 'short' },
} as const satisfies Record<string, Intl.DateTimeFormatOptions>;

/** A day as the chart and the table say it: 「12/7」, or 「12月7日 週一」. */
export function formatDay(day: string, locale: string, style: keyof typeof DAY_STYLES = 'long') {
  return new Intl.DateTimeFormat(locale, DAY_STYLES[style]).format(dateOfDay(day));
}

export interface AxisPoint {
  day: string;
  /** Absent: nothing was read that day. */
  value?: number;
}

/** The last {@link METRIC_DAYS} days up to `today`, oldest first, with what was read on each. */
export function axisOf(metric: Pick<CrewMetric, 'days'>, today: string): AxisPoint[] {
  const values = new Map(metric.days.map((each) => [each.day, each.value]));
  return Array.from({ length: METRIC_DAYS }, (_, index) => {
    const day = shiftDay(today, index - (METRIC_DAYS - 1));
    const value = values.get(day);
    return value === undefined ? { day } : { day, value };
  });
}

/** Better, worse, or neither: what a change's colour says. */
export type Tone = 'ok' | 'danger' | 'neutral';

export interface Change {
  /** Signed, rounded as it is written, so a change that reads 0 is none. */
  by: number;
  tone: Tone;
}

const asWritten = (value: number) => Math.round(value * 100) / 100 || 0;

export function toneOf(by: number, better: CrewMetricBetter | undefined): Tone {
  if (by === 0 || !better) return 'neutral';
  return by > 0 === (better === 'up') ? 'ok' : 'danger';
}

/** How the number moved since yesterday; none unless it was read today and yesterday. */
export function changeOf(metric: CrewMetric, today: string): Change | undefined {
  const values = new Map(metric.days.map((each) => [each.day, each.value]));
  const yesterday = values.get(shiftDay(today, -1));
  if (!values.has(today) || yesterday === undefined) return undefined;
  const by = asWritten(metric.value - yesterday);
  return { by, tone: toneOf(by, metric.better) };
}

function numberFormat(locale: string, value: number, sign?: 'exceptZero') {
  const options: Intl.NumberFormatOptions =
    Math.abs(value) >= COMPACT_FROM
      ? { notation: 'compact', maximumFractionDigits: 1 }
      : { maximumFractionDigits: 2 };
  return new Intl.NumberFormat(locale, { ...options, signDisplay: sign });
}

/** A number as a tile writes it: up to two decimals, and short from ten thousand. */
export function formatValue(value: number, locale: string): string {
  return numberFormat(locale, value).format(value || 0);
}

/** A number in full, for the table and a day's reading. */
export function formatExact(value: number, locale: string): string {
  return new Intl.NumberFormat(locale, { maximumFractionDigits: 2 }).format(value || 0);
}

/** A change with its sign: +3, -0.5, 0. */
export function formatChange(by: number, locale: string): string {
  return numberFormat(locale, by, 'exceptZero').format(by || 0);
}

/** A written number with the unit the command gave it. */
export function withUnit(text: string, unit: string | undefined): string {
  if (!unit) return text;
  return TIGHT_UNIT.test(unit) ? `${text}${unit}` : `${text} ${unit}`;
}

/** The last check did not work: the numbers shown were read before it. */
export function isStale({ readAt, checkedAt }: Pick<CrewDashboard, 'readAt' | 'checkedAt'>) {
  return (
    readAt !== undefined && checkedAt !== undefined && Date.parse(readAt) < Date.parse(checkedAt)
  );
}

export interface ProblemWords {
  text: string;
  /** The command's or the computer's own words: shown apart, never inside the sentence. */
  detail?: string;
}

const FAULTS: readonly CrewMetricFault[] = ['not_object', 'key', 'repeated', 'value', 'better'];

function faultWords(fault: CrewMetricFault | undefined, t: TFunction): string {
  const known = FAULTS.find((each) => each === fault);
  return known ? t(`crew.dashboard.fault.${known}`) : t('crew.dashboard.fault.other');
}

function sentenceOf(problem: CrewDashboardProblem, t: TFunction): string {
  switch (problem.kind) {
    case 'not_run':
      return t('crew.dashboard.problem.not_run');
    case 'timed_out':
      return t('crew.dashboard.problem.timed_out');
    case 'exited':
      return problem.code === undefined
        ? t('crew.dashboard.problem.signaled')
        : t('crew.dashboard.problem.exited', { code: problem.code });
    case 'not_json':
      return t('crew.dashboard.problem.not_json');
    case 'metric':
      return problem.metric === undefined
        ? t('crew.dashboard.problem.other')
        : t('crew.dashboard.problem.metric', {
            place: problem.metric,
            why: faultWords(problem.fault, t),
          });
    case 'too_many':
      return t('crew.dashboard.problem.too_many', { count: problem.count ?? 0 });
    case 'status':
      return t('crew.dashboard.problem.status');
    default:
      return t('crew.dashboard.problem.other');
  }
}

/** What went wrong, in the person's words, with what the command itself said kept apart. */
export function problemWords(problem: CrewDashboardProblem, t: TFunction): ProblemWords {
  const text = sentenceOf(problem, t);
  return problem.detail ? { text, detail: problem.detail } : { text };
}
