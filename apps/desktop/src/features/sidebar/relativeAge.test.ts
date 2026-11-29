import { describe, expect, it } from 'vitest';
import { ageOf } from './relativeAge';

const NOW = Date.parse('2026-11-17T12:00:00Z');
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

describe('ageOf', () => {
  it('takes the largest whole unit that has passed', () => {
    expect(ageOf(NOW - 20_000, NOW)).toEqual({ unit: 'now', count: 0 });
    expect(ageOf(NOW - 5 * MINUTE, NOW)).toEqual({ unit: 'minutes', count: 5 });
    expect(ageOf(NOW - 3 * HOUR - 59 * MINUTE, NOW)).toEqual({ unit: 'hours', count: 3 });
    expect(ageOf(NOW - 2 * DAY, NOW)).toEqual({ unit: 'days', count: 2 });
    expect(ageOf(NOW - 15 * DAY, NOW)).toEqual({ unit: 'weeks', count: 2 });
    expect(ageOf(NOW - 70 * DAY, NOW)).toEqual({ unit: 'months', count: 2 });
    expect(ageOf(NOW - 800 * DAY, NOW)).toEqual({ unit: 'years', count: 2 });
  });

  it('counts a time a little ahead, from another clock, as now', () => {
    expect(ageOf(NOW + 5 * MINUTE, NOW)).toEqual({ unit: 'now', count: 0 });
  });
});
