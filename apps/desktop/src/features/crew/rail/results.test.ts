import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewCounts, CrewGoal, CrewTask } from '@/ipc/types';
import { mergedWords, resultCounts } from './results';

const t = i18n.t.bind(i18n);

const goal = (id: string, patch: Partial<CrewCounts>) =>
  ({
    id,
    counts: {
      needsYou: 0,
      working: 0,
      waiting: 0,
      forLead: 0,
      closed: 0,
      landed: 0,
      unlanded: 0,
      unmerged: 0,
      ...patch,
    },
  }) as CrewGoal;

describe('what closed work came to', () => {
  const goals = [
    // One of its `unlanded` is done and still open.
    goal('o1', { closed: 5, landed: 3, unlanded: 2, unmerged: 1 }),
    goal('o2', { closed: 2, landed: 1, unlanded: 0, unmerged: 1 }),
  ];

  it('is the goal’s own, or every goal’s of the project', () => {
    expect(resultCounts(goals, goals[1] ?? null)).toEqual({ landed: 1, unlanded: 0, unmerged: 1 });
    expect(resultCounts(goals, null)).toEqual({ landed: 4, unlanded: 1, unmerged: 2 });
    expect(resultCounts([], null)).toEqual({ landed: 0, unlanded: 0, unmerged: 0 });
  });

  it('adds up to the closed ones, whatever is done and still open', () => {
    for (const scope of [...goals, null]) {
      const { landed, unlanded, unmerged } = resultCounts(goals, scope);
      const closed = (scope ? [scope] : goals).reduce((sum, each) => sum + each.counts.closed, 0);
      expect(landed + unlanded + unmerged).toBe(closed);
    }
  });

  it('says on a merged row whether its work reached the work branch', async () => {
    await i18n.changeLanguage('zh-TW');
    const closed = (patch: Partial<CrewTask>) =>
      ({
        state: 'closed',
        closed: { how: 'merged', by: 'lead', at: '2026-12-01T00:00:00Z' },
        ...patch,
      }) as CrewTask;
    expect(mergedWords(closed({ result: 'landed' }), t)).toEqual({
      text: '已合入工作分支',
      tone: 'ok',
    });
    expect(mergedWords(closed({ result: 'unlanded' }), t)).toEqual({
      text: '做完未驗收',
      tone: 'quiet',
    });
    // Any other row says how it ended, as before.
    expect(mergedWords(closed({}), t)).toBeNull();
    const discarded = closed({ result: 'unmerged' });
    discarded.closed = { how: 'discarded', by: 'lead', at: '2026-12-01T00:00:00Z' };
    expect(mergedWords(discarded, t)).toBeNull();
    expect(mergedWords({ state: 'done', result: 'unlanded' } as CrewTask, t)).toBeNull();
  });
});
