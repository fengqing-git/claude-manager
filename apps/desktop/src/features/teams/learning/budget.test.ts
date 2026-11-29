import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { apiError } from '@/ipc/errors';
import type { TeamJob } from '@/ipc/types';
import { dispatchWait } from '../dispatch/words';
import { budgetChoices, budgetRefusalOf, nextMidnight, restartClock, typedBudget } from './budget';

const t = i18n.t;

describe('a team’s budgets', () => {
  it('offer common numbers, with the one in use when the list leaves it out', () => {
    expect(budgetChoices('dailyRunHours', undefined)).toEqual([2, 4, 6, 8, 12, 16, 24, 36, 48, 72]);
    expect(budgetChoices('dailyRunHours', 8)).toContain(8);
    expect(budgetChoices('goalMaxTasks', 33)).toEqual([
      5, 10, 15, 20, 30, 33, 40, 50, 75, 100, 200,
    ]);
  });

  it('read a number typed in, full-width digits too; 0 is no limit', () => {
    expect(typedBudget('12')).toBe(12);
    expect(typedBudget(' １２０ ')).toBe(120);
    expect(typedBudget('1,000')).toBe(1000);
    expect(typedBudget('0')).toBe(0);
    expect(typedBudget('1.5')).toBeNull();
    expect(typedBudget('-3')).toBeNull();
    expect(typedBudget('八')).toBeNull();
    expect(typedBudget('')).toBeNull();
  });

  it('tell an out-of-range refusal by its field, with the daemon’s limit', () => {
    const refused = (field: string, limit?: string) =>
      budgetRefusalOf(
        apiError('invalid_request', 'out of range', {
          field,
          reason: 'out_of_range',
          ...(limit ? { limit } : {}),
        }),
      );
    expect(refused('dailyRunHours', '1000')).toEqual({ field: 'dailyRunHours', limit: 1000 });
    expect(refused('goalMaxTasks')).toEqual({ field: 'goalMaxTasks', limit: null });
    expect(refused('maxRunning', '1024')).toBeNull();
    expect(budgetRefusalOf(apiError('not_found', 'team gone'))).toBeNull();
  });

  it('start again at the next midnight, said on a 24-hour clock', () => {
    const late = new Date(2026, 10, 28, 22, 15).getTime();
    const midnight = nextMidnight(late);
    expect([midnight.getDate(), midnight.getHours(), midnight.getMinutes()]).toEqual([29, 0, 0]);
    expect(restartClock(midnight.toISOString(), 'zh-TW')).toBe('00:00');
    expect(restartClock(midnight.toISOString(), 'en')).toBe('00:00');
  });
});

describe('a task held by the day’s hours', () => {
  const waiting = (until?: string): Pick<TeamJob, 'waiting' | 'state' | 'place'> => ({
    state: 'queued',
    waiting: { reason: 'budget_reached', ...(until ? { until } : {}) },
  });

  it('says the hours are used and when it starts', () => {
    const until = nextMidnight(Date.now()).toISOString();
    expect(dispatchWait(waiting(until), t, () => 'never')).toBe(
      '今天的工作時數已用完，00:00 起再開始',
    );
    expect(dispatchWait(waiting(), t, () => 'never')).toBe('今天的工作時數已用完，午夜後再開始');
    // Running, it says nothing of waiting.
    expect(dispatchWait({ ...waiting(until), state: 'working' }, t, () => 'never')).toBeNull();
  });
});
