// A team's budgets (docs/team-dispatch.md〈預算〉): hours of task runs a day, counted from this
// computer's midnight, and tasks 監工 may hand out in one goal. The choices the 調度 sentences
// offer, why the daemon refused one, and the time a team that used its hours starts again.
import type { ApiError, TeamDispatchPolicy } from '@/ipc/types';

/** `MAX_DAILY_RUN_HOURS` and `MAX_GOAL_TASKS`: 0 removes a limit. */
export const BUDGET_LIMITS = { dailyRunHours: 1000, goalMaxTasks: 2000 } as const;

export type BudgetField = keyof typeof BUDGET_LIMITS;

/** What each sentence's menu offers before 「其他…」. */
export const BUDGET_CHOICES: Readonly<Record<BudgetField, readonly number[]>> = {
  dailyRunHours: [2, 4, 6, 8, 12, 16, 24, 36, 48, 72],
  goalMaxTasks: [5, 10, 15, 20, 30, 40, 50, 75, 100, 200],
};

export const budgetOf = (policy: TeamDispatchPolicy, field: BudgetField): number | undefined =>
  policy[field];

/** The menu's numbers, with the one in use when the list leaves it out. */
export function budgetChoices(field: BudgetField, current: number | undefined): number[] {
  const list = BUDGET_CHOICES[field];
  return current === undefined || list.includes(current)
    ? [...list]
    : [...list, current].sort((first, second) => first - second);
}

export interface BudgetRefusal {
  field: BudgetField;
  /** The largest the daemon takes, when it said. */
  limit: number | null;
}

/** Why `teams.setDispatchPolicy` refused a budget, when it was one out of range. */
export function budgetRefusalOf(error: ApiError): BudgetRefusal | null {
  const field = error.params?.field;
  if (error.code !== 'invalid_request' || error.params?.reason !== 'out_of_range') return null;
  if (field !== 'dailyRunHours' && field !== 'goalMaxTasks') return null;
  const limit = Number(error.params?.limit);
  return { field, limit: Number.isInteger(limit) && limit > 0 ? limit : null };
}

/**
 * A number the person typed for a budget: whole and not negative, full-width digits and
 * separators read too; null when it is not one. 0 means no limit.
 */
export function typedBudget(text: string): number | null {
  const plain = text
    .trim()
    .replace(/[０-９]/g, (digit) => String.fromCharCode(digit.charCodeAt(0) - 0xfee0))
    .replace(/[,，_\s]/g, '');
  if (!/^\d{1,7}$/.test(plain)) return null;
  return Number(plain);
}

/**
 * The time a team that used today's hours starts again, as a 24-hour clock: 「00:00」 (a day
 * whose midnight was skipped starts at its first hour).
 */
export function restartClock(until: string, locale: string): string {
  return new Intl.DateTimeFormat(locale, {
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(new Date(until));
}

/** The next local midnight after `now`: when a day's hours count again from zero. */
export function nextMidnight(now: number): Date {
  const next = new Date(now);
  next.setHours(24, 0, 0, 0);
  return next;
}
