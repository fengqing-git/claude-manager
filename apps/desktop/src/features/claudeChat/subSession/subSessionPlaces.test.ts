import { afterEach, describe, expect, it } from 'vitest';
import type { IndexedConversation } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import {
  followPlaces,
  type ListReading,
  type OwnLinks,
  recentlyWentOn,
  settleLinks,
} from './subSessionPlaces';
import { type SessionLink, useSubSessionStore } from './subSessionStore';
import { listed, listIn, terminal } from './subSessionTestParts';

const id = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;

const parentOf = (tabId: string) => terminal().tabs[tabId]?.parent;
const titleOf = (tabId: string) => useSubSessionStore.getState().titles[tabId];

/** A tab opened on conversation `n`, which has yet to start there. */
function open(n: number, options: { slot?: number; parent?: string } = {}): string {
  const { slot = 1, parent } = options;
  const resume = id(n);
  return terminal().openTab(slot, 'claude', '/work/app', { chat: true, resume, parent });
}

/** A tab in which conversation `n` runs. */
function run(n: number, options: { slot?: number; parent?: string } = {}): string {
  const tabId = open(n, options);
  terminal().updateTab(tabId, { phase: 'ready' });
  showChat(tabId, { sessionId: id(n) });
  return tabId;
}

afterEach(() => {
  for (const tabId of Object.keys(terminal().tabs)) useChatStore.getState().remove(tabId);
  terminal().closeAll();
  useSubSessionStore.setState({
    links: {},
    untold: [],
    former: {},
    titles: {},
    adopting: {},
    wentOn: {},
  });
});

describe('the tabs of the conversations the daemon lists', () => {
  it('go under the tab of the one the list has them under, and take the title it gives', () => {
    const [former, child, parent] = [run(3), run(2), run(1)];
    const conversations = [
      listed(id(1)),
      listed(id(2), { parent: id(1), givenTitle: 'Fix login' }),
      listed(id(3)),
    ];
    followPlaces(listIn(1, conversations));
    expect([former, child, parent].map(parentOf)).toEqual([undefined, parent, undefined]);
    expect(titleOf(child)).toBe('Fix login');

    // Moved since, in another window say. The title the tab goes by stays its own.
    const moved = conversations.with(1, listed(id(2), { parent: id(3), givenTitle: 'Newer' }));
    followPlaces(listIn(1, moved));
    expect(parentOf(child)).toBe(former);
    expect(titleOf(child)).toBe('Fix login');
  });

  it('go under none where the list has them under none, or under one with no tab here', () => {
    // The same conversation is open as another account's, which is no parent of this one's.
    run(1, { slot: 2 });
    const former = run(4);
    const [taken, across, closed] = [2, 3, 5].map((n) => run(n, { parent: former }));
    const conversations = [
      listed(id(2)),
      listed(id(3), { parent: id(1) }),
      listed(id(4)),
      listed(id(5), { parent: id(6) }),
      listed(id(6)),
    ];
    followPlaces(listIn(1, conversations));
    expect([taken, across, closed].map((tabId) => parentOf(tabId ?? ''))).toEqual([
      undefined,
      undefined,
      undefined,
    ]);
  });

  it('go under the same one, both tabs of a conversation that is open twice', () => {
    const [parent, former] = [run(1), run(3)];
    const both = [run(2, { parent: former }), run(2, { parent: former })];
    followPlaces(listIn(1, [listed(id(1)), listed(id(2), { parent: id(1) }), listed(id(3))]));
    expect(both.map(parentOf)).toEqual([parent, parent]);
  });

  it('are left alone where they are right already, or have yet to be listed', () => {
    const parent = run(1);
    run(2, { parent });
    const unlisted = run(3, { parent });
    const before = terminal();
    followPlaces(listIn(1, [listed(id(1)), listed(id(2), { parent: id(1) })]));
    expect(terminal()).toBe(before);
    expect(parentOf(unlisted)).toBe(parent);
  });

  it('change places with one another', () => {
    const first = run(1);
    const second = run(2, { parent: first });
    followPlaces(listIn(1, [listed(id(1), { parent: id(2) }), listed(id(2))]));
    expect([first, second].map(parentOf)).toEqual([second, undefined]);
  });

  it('keep the order they are in, which the list gives them', () => {
    const parent = run(1);
    const child = run(2);
    const later = run(3, { parent });
    terminal().arrange(1, [parent, child, later]);
    const under = { parent: id(1) };
    followPlaces(listIn(1, [listed(id(1)), listed(id(2), under), listed(id(3), under)]));
    expect(parentOf(child)).toBe(parent);
    expect(terminal().order[1]).toEqual([parent, child, later]);
  });

  it('stay where they were opened until their start told the daemon of it', () => {
    const parent = run(1);
    const copy = open(2, { parent });
    const conversations = [listed(id(1)), listed(id(2))];
    followPlaces(listIn(1, conversations));
    expect(parentOf(copy)).toBe(parent);
    showChat(copy, { sessionId: id(2) });
    followPlaces(listIn(1, conversations));
    expect(parentOf(copy)).toBeUndefined();
  });
});

describe('a tab that went on in a new session', () => {
  const wentOn = { [id(1)]: { tab: 'a', at: 5000 }, [id(2)]: { tab: 'b', at: 9000 } };

  it('stands in for the one it left in a list read before the daemon can have heard', () => {
    expect([...recentlyWentOn(wentOn, 5999)]).toEqual([
      [id(1), 'a'],
      [id(2), 'b'],
    ]);
    expect([...recentlyWentOn(wentOn, 6000)]).toEqual([[id(2), 'b']]);
  });

  it('is the same nothing after that, so that the list is not built again for it', () => {
    expect(recentlyWentOn(wentOn, 10_000).size).toBe(0);
    expect(recentlyWentOn(wentOn, 10_000)).toBe(recentlyWentOn({}, 20_000));
  });
});

describe('the window’s own links', () => {
  const link = (parent: number, patch: Partial<SessionLink> = {}): SessionLink => ({
    parent: id(parent),
    title: 'Fix login',
    at: 1,
    ...patch,
  });
  const READ_AT = 100_000;
  /** The links once a list was read, with no conversation open unless `reading` says so. */
  const settle = (
    own: OwnLinks,
    conversations: readonly IndexedConversation[],
    reading: Partial<ListReading> = {},
  ) => settleLinks(own, conversations, { readAt: READ_AT, isOpen: () => false, ...reading });

  it('take the parent and the title the list has', () => {
    const own = { links: { [id(2)]: link(1), [id(3)]: link(1), [id(4)]: link(1) }, untold: [] };
    const conversations = [
      listed(id(2), { parent: id(5), givenTitle: 'Newer' }),
      listed(id(3), { parent: id(5) }),
      listed(id(4), { parent: id(1), givenTitle: 'Newer' }),
    ];
    expect(settle(own, conversations)).toEqual({
      links: {
        [id(2)]: link(5, { title: 'Newer' }),
        [id(3)]: link(5),
        [id(4)]: link(1, { title: 'Newer' }),
      },
      untold: [],
      offers: [],
    });
  });

  it('are taken from the list where a conversation is open and has none', () => {
    const own = { links: {}, untold: [] };
    const conversations = [
      listed(id(2), { parent: id(1), givenTitle: 'Fix login' }),
      listed(id(3), { parent: id(1) }),
      listed(id(4), { parent: id(1) }),
      listed(id(5)),
    ];
    const isOpen = (session: string) => session !== id(4);
    expect(settle(own, conversations, { isOpen }).links).toEqual({
      [id(2)]: link(1, { at: expect.any(Number) }),
      [id(3)]: link(1, { at: expect.any(Number), title: '' }),
    });
  });

  it('go where the list has none, open or not', () => {
    const own = { links: { [id(2)]: link(1), [id(3)]: link(1), [id(4)]: link(1) }, untold: [] };
    const isOpen = (session: string) => session === id(3);
    // One that is not listed stays: the daemon has said nothing of it.
    const { links, offers } = settle(own, [listed(id(2)), listed(id(3))], { isOpen });
    expect(Object.keys(links)).toEqual([id(4)]);
    expect(offers).toEqual([]);
  });

  it('outlast a list read too soon to have heard of them, but not once one had them', () => {
    const own = { links: { [id(2)]: link(1, { at: READ_AT }) }, untold: [] };
    const without = [listed(id(2))];
    expect(settle(own, without, { readAt: READ_AT + 999 }).links).toBe(own.links);
    expect(settle(own, without, { readAt: READ_AT + 1000 }).links).toEqual({});

    const had = settle(own, [listed(id(2), { parent: id(1) })], { readAt: READ_AT + 10 });
    expect(Object.keys(had.links)).toEqual([id(2)]);
    expect(settle(had, without, { readAt: READ_AT + 20 }).links).toEqual({});
  });

  it('are offered where the list has none, if the daemon may not have heard of them', () => {
    const own = {
      links: {
        [id(2)]: link(1),
        [id(3)]: link(1, { title: '' }),
        [id(4)]: link(1),
        [id(5)]: link(1),
      },
      untold: [id(2), id(3), id(4), id(5)],
    };
    // The daemon knows of one, moved since; one is of no conversation of this account.
    const conversations = [listed(id(2)), listed(id(3)), listed(id(4), { parent: id(6) })];
    expect(settle(own, conversations)).toEqual({
      links: { ...own.links, [id(4)]: link(6) },
      untold: [id(2), id(3), id(5)],
      offers: [
        { session: id(2), parent: id(1), title: 'Fix login' },
        { session: id(3), parent: id(1), title: null },
      ],
    });
  });

  it('are offered for a title the list lacks, where it has the same parent', () => {
    const own = {
      links: { [id(2)]: link(1), [id(3)]: link(1), [id(4)]: link(1, { title: '' }) },
      untold: [id(2), id(3), id(4)],
    };
    const under = { parent: id(1) };
    const conversations = [
      listed(id(2), under),
      listed(id(3), { ...under, givenTitle: 'Fix login' }),
      listed(id(4), under),
    ];
    const { untold, offers } = settle(own, conversations);
    expect(offers).toEqual([{ session: id(2), parent: id(1), title: 'Fix login' }]);
    expect(untold).toEqual([id(2)]);
  });

  it('come back as they were where nothing changed', () => {
    const own = { links: { [id(2)]: link(1), [id(3)]: link(1) }, untold: [id(3)] };
    const settled = settle(own, [listed(id(2), { parent: id(1) }), listed(id(3))]);
    expect(settled.links).toBe(own.links);
    expect(settled.untold).toBe(own.untold);
  });
});
