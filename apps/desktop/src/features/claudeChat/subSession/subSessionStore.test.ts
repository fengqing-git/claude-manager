import { afterEach, expect, it, vi } from 'vitest';

const CHILD = 'fcc37304-d533-4895-8a39-cca58d2bacd2';
const PARENT = 'debca495-3106-4845-b849-2d9241cc5d80';
const LATER = '0b8f2f2e-7d43-4c1e-9a6e-3d2f1c0b9a87';

afterEach(() => {
  vi.useRealTimers();
});

/** A fresh launch, with `state` stored if given: the store reads it while its module loads. */
async function launch(state?: object) {
  if (state) localStorage.setItem('cm:sub-sessions', JSON.stringify({ state, version: 0 }));
  vi.resetModules();
  return import('./subSessionStore');
}

const link = (at: number) => ({ parent: PARENT, title: 'a', at });

it('takes back the links an earlier launch kept, and keeps them stored', async () => {
  localStorage.setItem(
    'cm:sub-sessions',
    JSON.stringify({
      state: { links: { [CHILD]: { parent: PARENT, title: '子任務測試', at: 1794850883442 } } },
      version: 0,
    }),
  );
  // A fresh launch: the store reads storage while its module loads.
  vi.resetModules();
  const { nameSubSession, useSubSessionStore } = await import('./subSessionStore');
  expect(useSubSessionStore.getState().links[CHILD]).toEqual({
    parent: PARENT,
    title: '子任務測試',
    at: 1794850883442,
  });
  nameSubSession('tab-1', 'Anything');
  expect(localStorage.getItem('cm:sub-sessions')).toContain(CHILD);
});

it('takes over the ids an earlier version kept with its links, the newest link’s first', async () => {
  const links = {
    [LATER]: { ...link(3), id: CHILD },
    'cleared-once': { ...link(2), id: CHILD },
    [CHILD]: { ...link(1), id: '../not an id' },
    itself: { ...link(0), id: 'itself' },
  };
  const { useSubSessionStore } = await launch({ links });
  expect(useSubSessionStore.getState().former).toEqual({ [CHILD]: LATER });
  expect(useSubSessionStore.getState().links[LATER]).toEqual(link(3));
});

it('keeps what conversations went by, each with what it goes by since, and keeps them stored', async () => {
  const odd = { a: 'b', 'not an id!': 'c', d: 7, e: 'e' };
  const { noteFormer, useSubSessionStore } = await launch({ links: {}, former: odd });
  const state = () => useSubSessionStore.getState();
  expect(state().former).toEqual({ a: 'b' });
  noteFormer('b', 'c');
  const known = state();
  noteFormer('b', 'c');
  noteFormer('b', 'b');
  noteFormer('not an id!', 'c');
  expect(state()).toBe(known);
  // Back in one it was in: what that went on as is over, so that following them comes to an end.
  noteFormer('c', 'b');
  expect(state().former).toEqual({ a: 'b', c: 'b' });
  expect((await launch()).useSubSessionStore.getState().former).toEqual({ a: 'b', c: 'b' });
});

it('forgets the oldest of those once there are too many', async () => {
  const many = Array.from({ length: 1001 }, (_, n) => [`before-${n}`, `since-${n}`]);
  const stored = { links: {}, former: Object.fromEntries(many) };
  const { noteFormer, useSubSessionStore } = await launch(stored);
  const former = () => Object.keys(useSubSessionStore.getState().former);
  expect(former()).toHaveLength(1000);
  noteFormer('before', 'since');
  expect(former()).toHaveLength(1000);
  expect(former()[0]).toBe('before');
  expect(former().at(-1)).toBe('before-998');
});

it('knows which links the daemon was not told of: an earlier version’s, and copies’', async () => {
  const links = { [CHILD]: link(1), [LATER]: link(2) };
  const { keepLink, keepNewLink, noteTold, useSubSessionStore } = await launch({ links });
  const untold = () => useSubSessionStore.getState().untold;
  expect(untold()).toEqual([CHILD, LATER]);
  keepLink('started-here', link(3));
  expect(untold()).toEqual([CHILD, LATER]);
  keepNewLink('copy', link(4));
  keepNewLink('copy', link(5));
  expect(untold()).toEqual([CHILD, LATER, 'copy']);
  noteTold([CHILD]);

  const next = (await launch()).useSubSessionStore.getState();
  expect([...next.untold].sort()).toEqual([LATER, 'copy']);
  expect(Object.keys(next.links).sort()).toEqual([LATER, 'copy', CHILD, 'started-here']);
});

it('counts a link as kept just now when the daemon hears of it, and when it gets its name', async () => {
  const links = { [CHILD]: link(1), [LATER]: link(2) };
  const { moveLink, noteTold, useSubSessionStore } = await launch({ links });
  const kept = () => useSubSessionStore.getState().links;
  vi.useFakeTimers({ toFake: ['Date'], now: 5000 });
  noteTold([CHILD]);
  expect(kept()).toEqual({ [CHILD]: link(5000), [LATER]: link(2) });

  vi.setSystemTime(6000);
  // Told already: the list has the say of it.
  noteTold([CHILD]);
  moveLink(LATER, 'named');
  expect(kept()).toEqual({ [CHILD]: link(5000), named: link(6000) });
});

it('says so of no link that is gone, whatever was stored', async () => {
  const links = Object.fromEntries(Array.from({ length: 300 }, (_, n) => [`s-${n}`, link(n)]));
  const { forgetSessionLinks, keepLink, moveLink, useSubSessionStore } = await launch({ links });
  const untold = () => useSubSessionStore.getState().untold;
  expect(untold()).toHaveLength(300);
  // One too many: the oldest goes.
  keepLink(CHILD, link(300));
  forgetSessionLinks('s-1');
  // Named by its agent at last, it is told of by that name.
  moveLink('s-2', LATER);
  expect(untold()).toHaveLength(298);
  expect(untold()).toContain(LATER);
  for (const child of ['s-0', 's-1', 's-2']) expect(untold()).not.toContain(child);

  const odd = await launch({ links: { a: link(1), c: link(2) }, untold: ['a', 'b', 7] });
  expect(odd.useSubSessionStore.getState().untold).toEqual(['a']);
});
