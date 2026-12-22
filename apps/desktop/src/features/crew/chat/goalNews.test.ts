import { renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { CrewCounts, CrewGoal } from '@/ipc/types';
import { resetGoalNews, useGoalNews } from './goalNews';

const KEY = 'cm:crew-goals-seen';

const goal = (id: string, patch: Partial<CrewGoal> = {}, counts: Partial<CrewCounts> = {}) =>
  ({
    id,
    state: 'idle',
    counts: {
      needsYou: 0,
      working: 0,
      waiting: 0,
      forLead: 0,
      closed: 0,
      landed: 0,
      unlanded: 0,
      unmerged: 0,
      ...counts,
    },
    ...patch,
  }) as CrewGoal;

const landed = (id: string, at: string, counts: Partial<CrewCounts> = {}) =>
  goal(id, { landing: { state: 'landed', into: 'main', ahead: 0, at } }, counts);

/** Its lead's program still runs, as it does for half an hour after the last turn. */
const LIVE: Partial<CrewGoal> = { state: 'running', chat: {} as never };

const MORNING = '2026-12-01T08:00:00Z';
const EVENING = '2026-12-01T20:00:00Z';

interface Look {
  goals: readonly CrewGoal[] | undefined;
  open?: string;
  project?: string;
  isHandedIn?: boolean;
}

function look(first: Look, use = useGoalNews) {
  const view = renderHook(
    ({ goals, open, project = 'g1', isHandedIn = false }: Look) =>
      use({ project, goals, isHandedIn, open }),
    { initialProps: first },
  );
  return {
    see: (next: Look) => view.rerender(next),
    signal: () => view.result.current.signal,
    unseen: () => [...view.result.current.unseen],
  };
}

beforeEach(resetGoalNews);

describe('what the goals beside the open one have for the person', () => {
  it('is nothing of what had finished before the project was first looked at', () => {
    const news = look({ goals: undefined, open: 'o1' });
    expect(news.signal()).toBeNull();
    news.see({ goals: [goal('o1'), landed('o2', MORNING)], open: 'o1' });
    expect([news.signal(), news.unseen()]).toEqual([null, []]);
  });

  it('is a goal that finished, until it is opened, and again once it finished anew', () => {
    const news = look({ goals: [goal('o1'), goal('o2')], open: 'o1' });
    news.see({ goals: [goal('o1'), landed('o2', MORNING)], open: 'o1' });
    expect([news.signal(), news.unseen()]).toEqual(['unseen', ['o2']]);

    news.see({ goals: [goal('o1'), landed('o2', MORNING)], open: 'o2' });
    expect(news.signal()).toBeNull();
    news.see({ goals: [goal('o1'), landed('o2', MORNING)], open: 'o1' });
    expect([news.signal(), news.unseen()]).toEqual([null, []]);

    // More work in it, then done again.
    news.see({ goals: [goal('o1'), landed('o2', MORNING, { working: 1 })], open: 'o1' });
    expect(news.unseen()).toEqual([]);
    news.see({ goals: [goal('o1'), landed('o2', EVENING)], open: 'o1' });
    expect(news.unseen()).toEqual(['o2']);
  });

  it('is nothing of a goal watched as it finished, once its lead’s program ends too', () => {
    const news = look({ goals: [goal('o1'), goal('o2', LIVE)], open: 'o2' });
    const finished = landed('o2', MORNING);
    news.see({ goals: [goal('o1'), { ...finished, ...LIVE }], open: 'o2' });
    news.see({ goals: [goal('o1'), { ...finished, ...LIVE }], open: 'o1' });
    expect(news.signal()).toBeNull();
    news.see({ goals: [goal('o1'), finished], open: 'o1' });
    expect([news.signal(), news.unseen()]).toEqual([null, []]);
  });

  it('is a goal that landed at once, but one that hands its work in only as its lead is done', () => {
    const landing = look({ goals: [goal('o1'), goal('o2', LIVE)], open: 'o1' });
    landing.see({ goals: [goal('o1'), { ...landed('o2', MORNING), ...LIVE }], open: 'o1' });
    expect(landing.unseen()).toEqual(['o2']);

    const [project, isHandedIn] = ['g2', true];
    const handed = look({ project, isHandedIn, goals: [goal('o1'), goal('o2', LIVE)], open: 'o1' });
    const closed = (patch: Partial<CrewGoal>) => [goal('o1'), goal('o2', patch, { closed: 1 })];
    handed.see({ project, isHandedIn, goals: closed(LIVE), open: 'o1' });
    expect(handed.unseen()).toEqual([]);
    handed.see({ project, isHandedIn, goals: closed({}), open: 'o1' });
    expect(handed.unseen()).toEqual(['o2']);
  });

  it('is nothing of the open goal itself, which is in sight', () => {
    const news = look({ goals: [goal('o1', {}, { needsYou: 2 }), goal('o2')], open: 'o1' });
    expect(news.signal()).toBeNull();
    news.see({ goals: [landed('o1', MORNING), goal('o2')], open: 'o1' });
    expect(news.signal()).toBeNull();
  });

  it('is an answer first where another goal waits for one', () => {
    const news = look({ goals: [goal('o1'), goal('o2'), goal('o3')], open: 'o1' });
    news.see({
      goals: [goal('o1'), landed('o2', MORNING), goal('o3', {}, { needsYou: 1 })],
      open: 'o1',
    });
    expect([news.signal(), news.unseen()]).toEqual(['waiting', ['o2']]);
  });

  it('counts the last task closed as the finish where the project hands work in', () => {
    const news = look({ goals: [goal('o1'), goal('o2', {}, { working: 1 })], isHandedIn: true });
    news.see({ goals: [goal('o1'), goal('o2', {}, { closed: 3 })], isHandedIn: true });
    expect(news.unseen()).toEqual(['o2']);
  });

  it('is kept for each project on its own, and until the next start', async () => {
    const news = look({ goals: [goal('o1'), goal('o2')], open: 'o1' });
    news.see({ goals: [goal('p1'), landed('p2', MORNING)], open: 'p1', project: 'g2' });
    expect(news.unseen()).toEqual([]);
    news.see({ goals: [goal('o1'), landed('o2', MORNING)], open: 'o1' });
    expect(news.unseen()).toEqual(['o2']);

    vi.resetModules();
    const again = await import('./goalNews');
    const goals = [goal('o1'), landed('o2', MORNING)];
    expect(look({ goals, open: 'o1' }, again.useGoalNews).unseen()).toEqual(['o2']);
  });

  it('starts anew from storage it cannot make sense of', async () => {
    for (const nonsense of ['{', '3', '{"g1":7}', '{"g1":{"o2":4}}']) {
      localStorage.setItem(KEY, nonsense);
      vi.resetModules();
      const fresh = await import('./goalNews');
      const news = look(
        { goals: [goal('o1'), landed('o2', MORNING)], open: 'o1' },
        fresh.useGoalNews,
      );
      expect(news.signal(), nonsense).toBe(nonsense.includes('o2') ? 'unseen' : null);
    }
  });
});
