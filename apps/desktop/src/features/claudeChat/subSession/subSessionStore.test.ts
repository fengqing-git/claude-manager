import { expect, it, vi } from 'vitest';

const CHILD = 'fcc37304-d533-4895-8a39-cca58d2bacd2';
const PARENT = 'debca495-3106-4845-b849-2d9241cc5d80';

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

it('keeps the id a sub-session was started under along its later sessions, and nothing else', async () => {
  const LATER = '0b8f2f2e-7d43-4c1e-9a6e-3d2f1c0b9a87';
  localStorage.setItem(
    'cm:sub-sessions',
    JSON.stringify({
      state: {
        links: {
          [LATER]: { parent: PARENT, title: 'a', at: 2, id: CHILD },
          [CHILD]: { parent: PARENT, title: 'a', at: 1, id: '../not an id' },
        },
      },
      version: 0,
    }),
  );
  vi.resetModules();
  const { keepLink, useSubSessionStore } = await import('./subSessionStore');
  expect(useSubSessionStore.getState().links[LATER]?.id).toBe(CHILD);
  expect(useSubSessionStore.getState().links[CHILD]).toEqual({ parent: PARENT, title: 'a', at: 1 });
  // Linked again, as each hello does: the id it was started under stays.
  keepLink(LATER, { parent: PARENT, title: 'b', at: 3 });
  expect(useSubSessionStore.getState().links[LATER]).toEqual({
    parent: PARENT,
    title: 'b',
    at: 3,
    id: CHILD,
  });
});
