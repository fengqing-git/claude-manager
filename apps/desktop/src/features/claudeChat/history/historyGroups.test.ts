import { describe, expect, it } from 'vitest';
import { sessionAge } from './historyGroups';
import { sessionTimeLabel } from './SessionTime';

const NOON = new Date(2026, 10, 4, 12, 0).getTime();

function at(month: number, day: number, hour = 12, year = 2026): number {
  return new Date(year, month - 1, day, hour).getTime();
}

describe('sessionAge', () => {
  it('goes by the calendar, not by 24 hours', () => {
    expect(sessionAge(at(11, 4, 0), NOON)).toBe('today');
    expect(sessionAge(at(11, 3, 23), NOON)).toBe('yesterday');
    expect(sessionAge(at(11, 3, 0), NOON)).toBe('yesterday');
    expect(sessionAge(at(11, 2, 23), NOON)).toBe('earlier');
  });
});

describe('sessionTimeLabel', () => {
  const format = { locale: 'en-US', relative: () => 'relative' };

  it('says how long ago today and yesterday', () => {
    expect(sessionTimeLabel(format, at(11, 4, 9), NOON)).toBe('relative');
    expect(sessionTimeLabel(format, at(11, 3, 9), NOON)).toBe('relative');
  });

  it('gives the date after that, with the year only when it differs', () => {
    expect(sessionTimeLabel(format, at(10, 3), NOON)).toBe('10/3');
    expect(sessionTimeLabel(format, at(10, 3, 12, 2025), NOON)).toBe('10/3/2025');
  });
});
