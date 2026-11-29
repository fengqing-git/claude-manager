// How long ago a conversation last changed, as short as a sidebar has room for: 「5 分」, 「3 天」.

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const WEEK = 7 * DAY;
const MONTH = 30 * DAY;
const YEAR = 365 * DAY;

export type AgeUnit = 'now' | 'minutes' | 'hours' | 'days' | 'weeks' | 'months' | 'years';

export interface Age {
  unit: AgeUnit;
  count: number;
}

/** The largest whole unit that has passed; a time a little in the future is now. */
export function ageOf(time: number, now: number): Age {
  const passed = Math.max(0, now - time);
  if (passed < MINUTE) return { unit: 'now', count: 0 };
  if (passed < HOUR) return { unit: 'minutes', count: Math.floor(passed / MINUTE) };
  if (passed < DAY) return { unit: 'hours', count: Math.floor(passed / HOUR) };
  if (passed < WEEK) return { unit: 'days', count: Math.floor(passed / DAY) };
  if (passed < MONTH) return { unit: 'weeks', count: Math.floor(passed / WEEK) };
  if (passed < YEAR) return { unit: 'months', count: Math.max(1, Math.floor(passed / MONTH)) };
  return { unit: 'years', count: Math.floor(passed / YEAR) };
}
