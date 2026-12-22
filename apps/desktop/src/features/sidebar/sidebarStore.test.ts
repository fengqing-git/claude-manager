import { afterEach, describe, expect, it } from 'vitest';
import {
  isUnseen,
  markSeen,
  meetAccount,
  revealProject,
  setFolded,
  setProjectOpen,
  useSidebarStore,
} from './sidebarStore';

const ACCOUNT = 'work';

afterEach(() => {
  useSidebarStore.setState({
    projects: {},
    folded: {},
    seen: {},
    more: {},
    query: {},
    reveal: null,
  });
});

describe('what the sidebar remembers', () => {
  it('keeps the person’s folds per account', () => {
    setProjectOpen(ACCOUNT, '/app', false);
    setFolded(ACCOUNT, 'session', true);
    setFolded(ACCOUNT, 'other', true);
    setFolded(ACCOUNT, 'other', false);
    expect(useSidebarStore.getState().projects).toEqual({ work: { '/app': false } });
    expect(useSidebarStore.getState().folded).toEqual({ work: { session: true } });
  });

  it('counts a conversation as new only once it changed after it was seen', () => {
    meetAccount(ACCOUNT, 1_000_000);
    meetAccount(ACCOUNT, 9_000_000);
    const seen = () => useSidebarStore.getState().seen[ACCOUNT];
    expect(seen()?.since).toBe(1_000_000);
    // Older than the first meeting: seen. A little after a look: still what was seen.
    expect(isUnseen(seen(), 'a', 900_000)).toBe(false);
    expect(isUnseen(seen(), 'a', 1_001_000)).toBe(false);
    expect(isUnseen(seen(), 'a', 1_100_000)).toBe(true);
    markSeen('a', 1_200_000);
    expect(isUnseen(seen(), 'a', 1_100_000)).toBe(false);
    // An earlier look never takes the place of a later one.
    markSeen('a', 1_000_000);
    expect(seen()?.at.a).toBe(1_200_000);
    expect(isUnseen(undefined, 'a', 5)).toBe(false);
  });

  it('counts what was seen in one account as seen in every account that lists it', () => {
    meetAccount(ACCOUNT, 1_000_000);
    meetAccount('personal', 1_000_000);
    markSeen('shared', 2_000_000);
    const { seen } = useSidebarStore.getState();
    expect(isUnseen(seen[ACCOUNT], 'shared', 1_900_000)).toBe(false);
    expect(isUnseen(seen.personal, 'shared', 1_900_000)).toBe(false);
    expect(isUnseen(seen.personal, 'shared', 2_100_000)).toBe(true);
  });

  it('remembers the 4000 looked at last, and forgets no other', () => {
    meetAccount(ACCOUNT, 0);
    const at = Object.fromEntries(
      Array.from({ length: 4000 }, (_, index) => [`s${index}`, index + 1]),
    );
    useSidebarStore.setState({ seen: { [ACCOUNT]: { since: 0, at } } });
    markSeen('new', 9000);
    const marks = useSidebarStore.getState().seen[ACCOUNT]?.at ?? {};
    expect(Object.keys(marks)).toHaveLength(4000);
    expect(marks).toMatchObject({ new: 9000, s1: 2 });
    expect(marks).not.toHaveProperty('s0');
  });

  it('opens a project in full when asked to show it, and clears the search', () => {
    useSidebarStore.setState({ query: { [ACCOUNT]: 'login' } });
    revealProject(ACCOUNT, '/app');
    const state = useSidebarStore.getState();
    expect(state.projects[ACCOUNT]?.['/app']).toBe(true);
    expect(state.more[ACCOUNT]?.['/app']).toBe(Number.MAX_SAFE_INTEGER);
    expect(state.query[ACCOUNT]).toBe('');
    expect(state.reveal).toEqual({ account: ACCOUNT, project: '/app', at: expect.any(Number) });
  });

  it('takes only well-formed entries back from storage', async () => {
    localStorage.setItem(
      'cm:sidebar',
      JSON.stringify({
        state: {
          projects: { work: { '/app': true, '/bad': 'yes', '': true } },
          folded: { work: { a: true, b: 1 } },
          seen: { work: { since: 5, at: { a: 7, b: -1 } }, other: { since: 'no' } },
        },
        version: 0,
      }),
    );
    await useSidebarStore.persist.rehydrate();
    const state = useSidebarStore.getState();
    expect(state.projects).toEqual({ work: { '/app': true } });
    expect(state.folded).toEqual({ work: { a: true } });
    expect(state.seen).toEqual({ work: { since: 5, at: { a: 7 } } });
    localStorage.removeItem('cm:sidebar');
  });
});
