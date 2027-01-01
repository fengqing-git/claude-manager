import { act, cleanup, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { carrySubSession, sessionTabOf } from '@/features/claudeChat/subSession/subSessionIds';
import { followSubSessions } from '@/features/claudeChat/subSession/subSessionLinks';
import {
  keepLink,
  nameSubSession,
  type SessionLink,
  useSubSessionStore,
} from '@/features/claudeChat/subSession/subSessionStore';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { personalConversation } from '@/ipc/mock/conversationIndex';
import { mockSessionId } from '@/ipc/mock/scripts/chatHistory';
import type { IndexedConversation, InstanceView } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useSidebarStore } from './sidebarStore';
import { buildSidebarTree, type SidebarTree, tabsInOrder } from './sidebarTree';
import { type SidebarData, useSidebarData } from './useSidebarData';
import {
  forgetOffers,
  useSeenTracking,
  useSubSessionSync,
  useTabOrderSync,
} from './useSidebarSync';

const NO_TABS: readonly string[] = [];
/** One with Codex in Personal's list, and its project. */
const SESSION = personalConversation(10);
const APP = '/Users/me/Developer/app';

/** A tree that lists the tabs as one column, in the order given. */
function treeOf(tabs: readonly (TerminalTab | undefined)[]): SidebarTree {
  const roots = tabs.flatMap((tab) =>
    tab
      ? [
          {
            kind: 'shell' as const,
            key: tab.id,
            tab,
            project: '/work',
            projectPath: '/work',
            children: [],
          },
        ]
      : [],
  );
  return {
    pinned: [],
    projects: [{ key: '/work', path: '/work', isLinuxOnly: false, updatedAt: 0, roots }],
    byKey: new Map(),
    parentOf: new Map(),
  };
}

/** Lists the tabs as the store has them, the last two swapped: a rule that flips the order. */
function Flipping() {
  const ids = useTerminalStore((state) => state.order[1] ?? NO_TABS);
  const tabs = useTerminalStore((state) => state.tabs);
  const swapped = [...ids.slice(0, -2), ...ids.slice(-2).reverse()];
  useTabOrderSync(1, treeOf(swapped.map((id) => tabs[id])));
  return null;
}

/** Lists the tabs as the store has them, the first moved to the end: three orders in turn. */
function Rotating() {
  const ids = useTerminalStore((state) => state.order[1] ?? NO_TABS);
  const tabs = useTerminalStore((state) => state.tabs);
  useTabOrderSync(1, treeOf([...ids.slice(1), ...ids.slice(0, 1)].map((id) => tabs[id])));
  return null;
}

/** Lists the tabs in the order it is given, whatever the store has. */
function Given({ ids }: { ids: readonly string[] }) {
  const tabs = useTerminalStore((state) => state.tabs);
  useTabOrderSync(1, treeOf(ids.map((id) => tabs[id])));
  return null;
}

const LISTED: IndexedConversation = {
  session: SESSION,
  project: APP,
  cwd: APP,
  isTitleCustom: false,
  isPasteOnly: false,
  updatedAt: '2026-11-17T12:00:00.000Z',
  isOpen: false,
  isHeadless: false,
};

/** The list as it is built from the tabs `ids`, of which `chat` has the conversation it knows. */
function Built({ ids, chat }: { ids: readonly string[]; chat: string }) {
  const tabs = useTerminalStore((state) => state.tabs);
  const open = ids.flatMap((id) => tabs[id] ?? []);
  const tree = buildSidebarTree({
    tabs: open.map((tab) => ({ tab, session: tab.id === chat ? SESSION : null })),
    conversations: [LISTED],
    projects: [],
    links: new Map(),
    pins: new Map(),
  });
  useTabOrderSync(1, tree);
  return null;
}

/** What the account's page keeps up of what was seen, its list put away. */
function Page({ view }: { view: InstanceView }) {
  const { index, tree, current } = useSidebarData(view);
  useSeenTracking(view.instance.id, index, tree, current);
  return null;
}

/** The conversation in a chat and, on screen, in the terminal beside it. */
function openBothSides(slot: number): { chat: string; terminal: string } {
  const { openTab, updateTab } = useTerminalStore.getState();
  const chat = openTab(slot, 'claude', APP, { chat: true, provider: 'codex', resume: SESSION });
  const continues = { provider: 'codex', session: SESSION, folder: APP } as const;
  const terminal = openTab(slot, 'shell', APP, { continues });
  for (const id of [chat, terminal]) updateTab(id, { phase: 'ready' });
  return { chat, terminal };
}

function openTabs(): [string, string, string] {
  const open = () => useTerminalStore.getState().openTab(1, 'shell', '/work');
  return [open(), open(), open()];
}

function countWrites(): { count: () => number; stop: () => void } {
  let writes = 0;
  const stop = useTerminalStore.subscribe((state, previous) => {
    if (state.order[1] !== previous.order[1]) writes += 1;
  });
  return { count: () => writes, stop };
}

const stored = () => useTerminalStore.getState().order[1];

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useSidebarStore.setState({ seen: {} });
});

describe('the tabs’ order following the sidebar', () => {
  it('stops rather than write back an order that brings back the one before (A→B→A)', () => {
    const [x, a, b] = openTabs();
    const writes = countWrites();
    expect(() => render(<Flipping />)).not.toThrow();
    writes.stop();
    expect(writes.count()).toBe(2);
    expect(stored()).toEqual([x, a, b]);
  });

  it('stops when the orders it writes go round three or more (A→B→C→A)', () => {
    const [x, a, b] = openTabs();
    const writes = countWrites();
    expect(() => render(<Rotating />)).not.toThrow();
    writes.stop();
    expect(writes.count()).toBe(3);
    expect(stored()).toEqual([x, a, b]);
  });

  it('follows the list back to an earlier order once the tabs stood in its order', () => {
    const [x, a, b] = openTabs();
    const writes = countWrites();
    const view = render(<Given ids={[x, b, a]} />);
    expect(stored()).toEqual([x, b, a]);
    view.rerender(<Given ids={[x, a, b]} />);
    expect(stored()).toEqual([x, a, b]);
    view.rerender(<Given ids={[x, b, a]} />);
    expect(stored()).toEqual([x, b, a]);
    writes.stop();
    expect(writes.count()).toBe(3);
  });

  it('takes a conversation’s terminal along with its chat, though their row is one', () => {
    const { chat, terminal } = openBothSides(1);
    const shell = useTerminalStore.getState().openTab(1, 'shell', APP);
    render(<Built ids={[chat, terminal, shell]} chat={chat} />);
    // The list has a shell before the conversations it knows.
    expect(stored()).toEqual([shell, chat, terminal]);
  });
});

describe('what the person has seen', () => {
  it('is a conversation whose terminal they look at, as its chat would be', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const view = sampleInstance('personal');
    const { id, slot } = view.instance;
    openBothSides(slot);
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    connection.scenarios.codex.play(slot, 'signedIn');
    const { unmount } = renderWithProviders(<Page view={view} />, { connection });
    const seenAt = () => useSidebarStore.getState().seen[id]?.at[SESSION];
    await waitFor(() => expect(seenAt()).toBeGreaterThan(0));
    unmount();
  });
});

describe('whose sub-session a conversation is', () => {
  const { slot } = sampleInstance('personal').instance;
  // Personal's conversations, all at the top until somebody says otherwise. Work has the first two.
  const [FIRST, SECOND] = [mockSessionId(1), mockSessionId(2)];
  const [CHILD, COPY] = [personalConversation(1), personalConversation(2)];
  /** One Work has, at the top too, and Personal does not. */
  const WORKS = mockSessionId(3);
  /** Of no conversation the account has. */
  const UNLISTED = '0192f7a0-0009-7000-8000-000000000001';
  const STORED = 'cm:sub-sessions';
  const LINK_CALLS = ['conversations.link', 'conversations.fillInLinks'];

  let sidebar: SidebarData | null = null;
  let leave = () => {};

  /** What an account's page keeps up of sub-sessions, its list put away. */
  function Nesting({ view }: { view: InstanceView }) {
    sidebar = useSidebarData(view);
    useSubSessionSync(view.instance.id, sidebar);
    useTabOrderSync(view.instance.slot, sidebar.tree);
    return null;
  }

  /** The account's daemon; an older one knows nothing of links to fill in. */
  function connect({ isOlder = false } = {}) {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const { call } = connection.client;
    const spy = vi
      .spyOn(connection.client, 'call')
      .mockImplementation(((method, params) =>
        isOlder && method === 'conversations.fillInLinks'
          ? Promise.reject(apiError('invalid_request', 'unknown method'))
          : call(method, params)) as DaemonClient['call']);
    return {
      connection,
      spy,
      /** Another window, a phone or the daemon itself puts it under `parent`, or under none. */
      link: (session: string, parent: string | null, title: string | null = null) =>
        act(() => call('conversations.link', { instance: ids.personal, session, parent, title })),
      /** What this window told the daemon of links since it was opened. */
      told: () => spy.mock.calls.filter(([method]) => LINK_CALLS.includes(method)),
    };
  }

  async function show(
    { connection, spy }: ReturnType<typeof connect>,
    account: 'personal' | 'work' = 'personal',
  ): Promise<void> {
    cleanup();
    sidebar = null;
    spy.mockClear();
    const page = <Nesting view={sampleInstance(account)} />;
    leave = renderWithProviders(page, { connection }).unmount;
    await waitFor(() => expect(sidebar?.index).toBeTruthy());
  }

  /** A tab in which `session` runs. */
  function run(session: string, parent?: string): string {
    const { openTab, updateTab } = useTerminalStore.getState();
    let id = '';
    act(() => {
      id = openTab(slot, 'claude', APP, { chat: true, resume: session, parent });
      updateTab(id, { phase: 'ready' });
      showChat(id, { sessionId: session });
    });
    return id;
  }

  function close(tabId: string): void {
    act(() => {
      useTerminalStore.getState().closeTab(tabId);
      useChatStore.getState().remove(tabId);
    });
  }

  /** `COPY` takes the tab's place, as `branch` has it: Codex names it only once it runs. */
  function rewind(tabId: string, provider: 'claude' | 'codex'): string {
    const isNamedLate = provider === 'codex';
    const { openTab, updateTab } = useTerminalStore.getState();
    let copy = '';
    act(() => {
      copy = openTab(slot, 'claude', APP, {
        chat: true,
        provider,
        resume: isNamedLate ? undefined : COPY,
        parent: parentOf(tabId),
      });
      carrySubSession(tabId, copy, isNamedLate ? undefined : COPY);
      if (isNamedLate) updateTab(copy, { standIn: UNLISTED });
      showChat(copy, { sessionId: isNamedLate ? UNLISTED : COPY });
    });
    close(tabId);
    if (isNamedLate) act(() => patchChat(copy, { sessionId: COPY }));
    return copy;
  }

  const pass = (milliseconds: number) => act(() => vi.advanceTimersByTimeAsync(milliseconds));

  const openTabIds = () => useTerminalStore.getState().order[slot] ?? [];
  /** The row a conversation is under in the list. */
  const rowAbove = (session: string) => sidebar?.tree.parentOf.get(session);
  const parentOf = (tabId: string) => useTerminalStore.getState().tabs[tabId]?.parent;
  const own = () => useSubSessionStore.getState();
  const linkTo = (parent: string, title = 'Fix login'): SessionLink => ({ parent, title, at: 1 });
  const filledIn = (...links: { session: string; parent: string; title: string | null }[]) => [
    ['conversations.fillInLinks', { instance: ids.personal, links }],
  ];

  function forget(): void {
    for (const id of openTabIds()) useChatStore.getState().remove(id);
    useTerminalStore.getState().closeAll();
    useSubSessionStore.setState({
      links: {},
      untold: [],
      former: {},
      titles: {},
      adopting: {},
      wentOn: {},
    });
    forgetOffers();
  }

  /** The app starts with this in its storage, and nothing else. */
  async function launch(stored: string): Promise<void> {
    cleanup();
    forget();
    localStorage.setItem(STORED, stored);
    await useSubSessionStore.persist.rehydrate();
  }

  const relaunch = () => launch(localStorage.getItem(STORED) ?? '');
  /** As a version that kept links to itself left them. */
  const launchAfterUpdate = (links: Record<string, SessionLink>) =>
    launch(JSON.stringify({ state: { links }, version: 0 }));

  beforeEach(() => followSubSessions());

  afterEach(() => {
    vi.useRealTimers();
    leave();
    forget();
  });

  it('is what the daemon says last, whatever this window kept, then and after', async () => {
    const daemon = connect();
    await daemon.link(CHILD, FIRST, 'Fix login');
    keepLink(CHILD, linkTo(FIRST));
    const [first, second, child] = [run(FIRST), run(SECOND), run(CHILD)];
    await show(daemon);
    await waitFor(() => expect(parentOf(child)).toBe(first));

    vi.useFakeTimers();
    await daemon.link(CHILD, SECOND);
    for (const wait of [100, 30_000]) {
      await pass(wait);
      expect(rowAbove(CHILD)).toBe(SECOND);
      expect(parentOf(child)).toBe(second);
    }
    expect(own().links[CHILD]).toMatchObject({ parent: SECOND, title: 'Fix login' });
    expect(daemon.told()).toEqual([]);

    vi.useRealTimers();
    await relaunch();
    const [again, secondAgain] = [run(CHILD), run(SECOND)];
    await show(daemon);
    await waitFor(() => expect(parentOf(again)).toBe(secondAgain));
    expect(rowAbove(CHILD)).toBe(SECOND);
    expect(daemon.told()).toEqual([]);
  });

  it.each([
    ['the sub-session', [CHILD, FIRST]],
    ['its parent', [FIRST, CHILD]],
  ])('comes out the same whichever is opened first: %s', async (_, sessions) => {
    const daemon = connect();
    await daemon.link(CHILD, FIRST, 'Fix login');
    await show(daemon);
    const tabs = new Map(sessions.map((session) => [session, run(session)]));
    const [parent, child] = [tabs.get(FIRST) ?? '', tabs.get(CHILD) ?? ''];
    await waitFor(() => expect(parentOf(child)).toBe(parent));
    expect(rowAbove(CHILD)).toBe(FIRST);
    expect(own().titles[child]).toBe('Fix login');
    expect(openTabIds()).toEqual([parent, child]);
    expect(sidebar && tabsInOrder(sidebar.tree)).toEqual([parent, child]);
  });

  it('is offered once where an earlier version kept it to itself, and never again', async () => {
    const daemon = connect();
    await daemon.link(CHILD, FIRST);
    await daemon.link(COPY, SECOND, 'Moved');
    await launchAfterUpdate({
      [SECOND]: linkTo(FIRST),
      // The daemon has it there too, without a title.
      [CHILD]: linkTo(FIRST, 'Write tests'),
      // Moved since.
      [COPY]: linkTo(FIRST),
      [UNLISTED]: linkTo(FIRST),
    });
    await show(daemon);
    await waitFor(() => expect(rowAbove(SECOND)).toBe(FIRST));
    expect(daemon.told()).toEqual(
      filledIn(
        { session: CHILD, parent: FIRST, title: 'Write tests' },
        { session: SECOND, parent: FIRST, title: 'Fix login' },
      ),
    );
    expect(rowAbove(COPY)).toBe(SECOND);
    await waitFor(() => expect(own().untold).toEqual([UNLISTED]));

    await daemon.link(SECOND, null);
    await waitFor(() => expect(rowAbove(SECOND)).toBeUndefined());
    await relaunch();
    await show(daemon);
    // Taken out: the window forgets it too.
    await waitFor(() => expect(own().links[SECOND]).toBeUndefined());
    expect(rowAbove(SECOND)).toBeUndefined();
    expect(daemon.told()).toEqual([]);
  });

  it('is offered once a launch to a daemon that does not take it', async () => {
    const daemon = connect({ isOlder: true });
    await launchAfterUpdate({ [CHILD]: linkTo(FIRST) });
    const offer = filledIn({ session: CHILD, parent: FIRST, title: 'Fix login' });
    await show(daemon);
    expect(daemon.told()).toEqual(offer);
    // The list is read again, and tabs come and go.
    close(run(CHILD));
    await daemon.link(SECOND, FIRST);
    await waitFor(() => expect(rowAbove(SECOND)).toBe(FIRST));
    expect(daemon.told()).toEqual(offer);
    expect(own().untold).toEqual([CHILD]);

    await relaunch();
    await show(daemon);
    expect(daemon.told()).toEqual(offer);
  });

  it('is offered once where it was taken out before, then forgotten', async () => {
    const daemon = connect();
    await daemon.link(SECOND, FIRST);
    await daemon.link(SECOND, null);
    await launchAfterUpdate({ [SECOND]: linkTo(FIRST) });
    await show(daemon);
    await waitFor(() => expect(own().untold).toEqual([]));
    expect(daemon.told()).toEqual(filledIn({ session: SECOND, parent: FIRST, title: 'Fix login' }));

    await relaunch();
    await show(daemon);
    vi.useFakeTimers();
    await pass(1000);
    // The list is read again.
    await daemon.link(CHILD, FIRST);
    await pass(100);
    expect(rowAbove(CHILD)).toBe(FIRST);
    expect(rowAbove(SECOND)).toBeUndefined();
    expect(own().links).toEqual({});
    expect(daemon.told()).toEqual([]);
  });

  it('is offered to the account it is open in, not to another that has it too', async () => {
    const daemon = connect();
    await launchAfterUpdate({ [SECOND]: linkTo(FIRST), [WORKS]: linkTo(FIRST) });
    run(SECOND);
    await show(daemon, 'work');
    await waitFor(() =>
      expect(daemon.told()).toMatchObject([
        ['conversations.fillInLinks', { instance: ids.work, links: [{ session: WORKS }] }],
      ]),
    );
    await show(daemon);
    await waitFor(() => expect(rowAbove(SECOND)).toBe(FIRST));
    expect(daemon.told()).toEqual(filledIn({ session: SECOND, parent: FIRST, title: 'Fix login' }));
  });

  it('is not told by this window of one started here: the daemon hears of that', async () => {
    const daemon = connect();
    await show(daemon);
    const parent = run(FIRST);
    const child = run(CHILD, parent);
    expect(own().links[CHILD]).toMatchObject({ parent: FIRST });
    await daemon.link(CHILD, FIRST, 'Fix login');
    await waitFor(() => expect(rowAbove(CHILD)).toBe(FIRST));
    expect(parentOf(child)).toBe(parent);
    expect(own().links[CHILD]).toMatchObject({ parent: FIRST, title: 'Fix login' });
    expect(daemon.told()).toEqual([]);
  });

  it('is nobody’s once the daemon took it out, its link gone though its tab is open', async () => {
    const daemon = connect();
    await daemon.link(CHILD, FIRST, 'Fix login');
    const [parent, child] = [run(FIRST), run(CHILD)];
    await show(daemon);
    await waitFor(() => expect(parentOf(child)).toBe(parent));
    expect(own().links[CHILD]).toMatchObject({ parent: FIRST });
    await daemon.link(CHILD, null);
    await waitFor(() => expect(parentOf(child)).toBeUndefined());
    expect(rowAbove(CHILD)).toBeUndefined();
    expect(own().links).toEqual({});
    expect(daemon.told()).toEqual([]);
  });

  it.each(['claude', 'codex'] as const)(
    'is nobody’s in a rewind’s copy either once it was taken out: %s',
    async (provider) => {
      const daemon = connect();
      await daemon.link(CHILD, FIRST, 'Fix login');
      const [parent, child] = [run(FIRST), run(CHILD)];
      await show(daemon);
      await waitFor(() => expect(parentOf(child)).toBe(parent));
      await daemon.link(CHILD, null);
      await waitFor(() => expect(parentOf(child)).toBeUndefined());

      const copy = rewind(child, provider);
      // The list is read again, and has the copy.
      await daemon.link(SECOND, FIRST);
      await waitFor(() => expect(rowAbove(SECOND)).toBe(FIRST));
      expect(rowAbove(COPY)).toBeUndefined();
      expect(parentOf(copy)).toBeUndefined();
      expect(own().links).toEqual({});
      expect(own().untold).toEqual([]);
      expect(daemon.told()).toEqual([]);
      // Where its former parent's card leads.
      expect(sessionTabOf(slot, CHILD)).toBe(copy);
    },
  );

  it('is not forgotten for the list of another account than the one it is open in', async () => {
    const link = linkTo(FIRST);
    keepLink(SECOND, link);
    keepLink(WORKS, linkTo(FIRST));
    run(SECOND);
    // Work has both under none.
    await show(connect(), 'work');
    await waitFor(() => expect(own().links).toEqual({ [SECOND]: link }));
  });

  it('stays with the tab of a parent that goes on in a new session', async () => {
    const daemon = connect();
    await daemon.link(CHILD, FIRST, 'Fix login');
    const [parent, child] = [run(FIRST), run(CHILD)];
    await show(daemon);
    await waitFor(() => expect(parentOf(child)).toBe(parent));

    const expectWithParent = () => {
      expect(rowAbove(CHILD)).toBe(UNLISTED);
      expect(parentOf(child)).toBe(parent);
    };
    // `/clear`: the tab says so first, and the list is read again before the daemon has it.
    vi.useFakeTimers();
    act(() => patchChat(parent, { sessionId: UNLISTED }));
    expectWithParent();
    await pass(500);
    expectWithParent();
    await daemon.link(CHILD, UNLISTED);
    await pass(1000);
    await daemon.link(SECOND, FIRST);
    await pass(100);
    expect(rowAbove(SECOND)).toBe(FIRST);
    expectWithParent();
    expect(own().links[CHILD]?.parent).toBe(UNLISTED);

    // By now the earlier session means its own row, which has no tab.
    await daemon.link(CHILD, FIRST);
    await pass(100);
    expect(rowAbove(CHILD)).toBe(FIRST);
    expect(parentOf(child)).toBeUndefined();
  });

  it('goes by the title the daemon has, not an older one of its tab or link', async () => {
    const daemon = connect();
    await daemon.link(CHILD, FIRST, 'Newer');
    keepLink(CHILD, linkTo(FIRST, 'Older'));
    const child = run(CHILD);
    nameSubSession(child, 'Older');
    await show(daemon);
    await waitFor(() => expect(sidebar?.titles.get(CHILD)?.title).toBe('Newer'));
    expect(own().links[CHILD]?.title).toBe('Newer');
  });

  it.each(['claude', 'codex'] as const)(
    'goes along to a rewind’s copy, though its parent is not open: %s',
    async (provider) => {
      const daemon = connect();
      await daemon.link(CHILD, FIRST, 'Fix login');
      const child = run(CHILD);
      await show(daemon);
      // Opened from the list, which this window had no link of.
      const link = { parent: FIRST, title: 'Fix login' };
      await waitFor(() => expect(own().links[CHILD]).toMatchObject(link));

      rewind(child, provider);
      await waitFor(() => expect(rowAbove(COPY)).toBe(FIRST));
      expect(daemon.told()).toEqual(filledIn({ session: COPY, ...link }));
      await waitFor(() => expect(own().untold).toEqual([]));
    },
  );
});
