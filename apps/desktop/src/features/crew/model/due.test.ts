import { describe, expect, it } from 'vitest';
import { dueStageOf } from './due';

const ASKED = '2026-12-01T06:00:00.000Z';
const minutesIn = (minutes: number) => Date.parse(ASKED) + minutes * 60_000;
const dueIn = (minutes: number) => new Date(minutesIn(minutes)).toISOString();

describe('a due time', () => {
  it('nears in its last hour, then passes', () => {
    const due = dueIn(300);
    expect(dueStageOf(due, ASKED, minutesIn(239))).toBe('later');
    expect(dueStageOf(due, ASKED, minutesIn(240))).toBe('soon');
    expect(dueStageOf(due, ASKED, minutesIn(300))).toBe('overdue');
  });

  it('nears in the last quarter of a time shorter than four hours', () => {
    const due = dueIn(40);
    expect(dueStageOf(due, ASKED, minutesIn(29))).toBe('later');
    expect(dueStageOf(due, ASKED, minutesIn(30))).toBe('soon');
    expect(dueStageOf(due, ASKED, minutesIn(41))).toBe('overdue');
  });
});
