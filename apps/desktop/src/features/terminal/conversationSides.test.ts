import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { buildSidebarTree, tabsOf } from '@/features/sidebar/sidebarTree';
import type { Provider } from '@/ipc/types';
import { sessionOf } from './conversationLabels';
import {
  lastSide,
  mainSide,
  openInOrder,
  showOpenAt,
  sidesOf,
  stepThroughOpen,
} from './conversationSides';
import { closeTabByPerson, closeTabs } from './tabActions';
import { type TabPhase, useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({ disposeTerminal: vi.fn() }));

const APP = '/Users/me/app';
const SESSION = '0f8fad5b-d9cb-469f-a165-70867728950e';
const OTHER = '7c9e6679-7425-40de-944b-e07fc1f90ae7';

interface Side {
  slot?: number;
  session?: string;
  provider?: Provider;
  phase?: TabPhase;
}

const store = () => useTerminalStore.getState();
const shown = () => store().active[1];
const look = (id: string) => store().activateTab(1, id);
const sides = (id: string) => sidesOf(id).map((side) => side.id);

function openChat({ slot = 1, session = SESSION, provider = 'codex', phase = 'ready' }: Side = {}) {
  const id = store().openTab(slot, 'claude', APP, { chat: true, provider });
  store().updateTab(id, { phase });
  showChat(id, { sessionId: session });
  return id;
}

function openTerminal({
  slot = 1,
  session = SESSION,
  provider = 'codex',
  phase = 'ready',
}: Side = {}) {
  const continues = { provider, session, folder: APP };
  const id = store().openTab(slot, 'shell', APP, { continues });
  store().updateTab(id, { phase });
  return id;
}

const openShell = () => store().openTab(1, 'shell', APP);

/** The tabs each row of the list stands for. */
function rows(): string[][] {
  const { tabs, order } = store();
  const { chats } = useChatStore.getState();
  const open = (order[1] ?? []).flatMap((id) => tabs[id] ?? []);
  const tree = buildSidebarTree({
    tabs: open.map((tab) => ({
      tab,
      session: tab.kind === 'claude' ? sessionOf(tab, chats[tab.id]) : null,
    })),
    conversations: [],
    projects: [],
    links: new Map(),
    pins: new Map(),
  });
  return [...tree.byKey.values()].map((node) => tabsOf(node).map(({ id }) => id));
}

afterEach(() => {
  store().closeAll();
  useChatStore.setState({ chats: {} });
});

describe('the two sides of a conversation', () => {
  it.each(['codex', 'claude'] as const)(
    'are its chat, then its terminal, whichever is asked and whoever it is with: %s',
    (provider) => {
      const terminal = openTerminal({ provider });
      const chat = openChat({ provider });
      for (const side of [chat, terminal]) {
        expect(sides(side)).toEqual([chat, terminal]);
        expect(mainSide(side)).toBe(chat);
      }
    },
  );

  it('are only itself for any other tab', () => {
    openChat();
    openTerminal();
    const another = openChat({ session: OTHER });
    const unsaid = store().openTab(1, 'claude', APP, { chat: true, provider: 'codex' });
    for (const id of [another, unsaid, openShell()]) {
      expect(sides(id)).toEqual([id]);
      expect(mainSide(id)).toBe(id);
      expect(lastSide(id)).toBe(id);
    }
    expect(sides('gone')).toEqual([]);
    expect(mainSide('gone')).toBe('gone');
  });

  it('are the terminal alone once the chat is on another conversation', () => {
    const chat = openChat();
    const terminal = openTerminal();
    patchChat(chat, { sessionId: OTHER });
    expect(sides(terminal)).toEqual([terminal]);
    expect(sides(chat)).toEqual([chat]);
    for (const phase of ['ready', 'exited'] as const) {
      store().updateTab(terminal, { phase });
      expect(mainSide(terminal), phase).toBe(terminal);
      expect(lastSide(terminal), phase).toBe(terminal);
    }
  });

  it('are the chat that runs, though one that ended was looked at later', () => {
    const ended = openChat({ phase: 'exited' });
    const running = openChat();
    const terminal = openTerminal();
    look(ended);
    look(terminal);
    expect(sides(terminal)).toEqual([running, terminal]);
    expect(sides(ended)).toEqual([ended]);
  });

  it.each<[string, TabPhase, TabPhase]>([
    ['one runs', 'exited', 'ready'],
    ['both run', 'ready', 'ready'],
    ['neither runs any more', 'exited', 'exited'],
  ])(
    'are the tabs its row in the list stands for, with two of each open: %s',
    (_, first, second) => {
      const chat = openChat({ phase: first });
      openTerminal({ phase: first });
      openTerminal({ phase: second });
      look(openChat({ phase: second }));
      openTerminal({ phase: 'failed' });
      openShell();
      look(chat);
      const listed = rows();
      expect(listed.map((row) => row.length).sort()).toEqual([1, 1, 1, 1, 2]);
      for (const row of listed) for (const id of row) expect(sides(id)).toEqual(row);
    },
  );

  it('are each account’s own, the same conversation open in both or not', () => {
    const chat = openChat();
    const terminal = openTerminal();
    const elsewhere = openChat({ slot: 2 });
    expect(sides(elsewhere)).toEqual([elsewhere]);
    const beside = openTerminal({ slot: 2 });
    expect(sides(elsewhere)).toEqual([elsewhere, beside]);
    expect(sides(terminal)).toEqual([chat, terminal]);
    expect(openInOrder(2)).toEqual([elsewhere]);
  });
});

describe('the side looked at last', () => {
  it('is the one on screen, then the one left last, however quickly they took turns', () => {
    // All within a millisecond: no time tells which came last.
    vi.spyOn(Date, 'now').mockReturnValue(Date.UTC(2026, 10, 17));
    const chat = openChat();
    const terminal = openTerminal();
    const shell = openShell();
    const both = () => [lastSide(chat), lastSide(terminal)];
    for (const [first, last] of [
      [chat, terminal],
      [terminal, chat],
      [chat, terminal],
    ] as const) {
      look(first);
      look(last);
      expect(both()).toEqual([last, last]);
      look(shell);
      expect(both()).toEqual([last, last]);
    }
  });

  it('is the chat once the terminal is over, though not for one that could not start', () => {
    const chat = openChat();
    const terminal = openTerminal();
    for (const [phase, side] of [
      ['failed', terminal],
      ['exited', chat],
    ] as const) {
      store().updateTab(terminal, { phase });
      expect([lastSide(chat), lastSide(terminal)], phase).toEqual([side, side]);
    }
  });
});

describe('the keys that go through what is open', () => {
  /** A shell, the conversation with both its sides, then another conversation. */
  function open() {
    const shell = openShell();
    const chat = openChat();
    const terminal = openTerminal();
    const another = openChat({ session: OTHER });
    return { shell, chat, terminal, another };
  }

  it('count a conversation once, and a second terminal of it by itself', () => {
    const { shell, chat, terminal, another } = open();
    expect(openInOrder(1)).toEqual([shell, chat, another]);
    const second = openTerminal({ phase: 'exited' });
    expect(openInOrder(1)).toEqual([shell, chat, another, second]);
    store().closeTab(chat);
    expect(openInOrder(1)).toEqual([shell, terminal, another, second]);
  });

  it('bring back the side looked at last by its number', () => {
    const { shell, chat, terminal, another } = open();
    for (const side of [terminal, chat]) {
      look(side);
      showOpenAt(1, 2);
      expect(shown()).toBe(another);
      showOpenAt(1, 1);
      expect(shown()).toBe(side);
    }
    showOpenAt(1, 0);
    expect(shown()).toBe(shell);
    showOpenAt(1, 3);
    expect(shown()).toBe(shell);
  });

  it('step on from either side to what is next to the conversation, around the ends', () => {
    const { shell, chat, terminal, another } = open();
    for (const side of [terminal, chat]) {
      look(side);
      stepThroughOpen(1, 1);
      expect(shown()).toBe(another);
      stepThroughOpen(1, 1);
      expect(shown()).toBe(shell);
      stepThroughOpen(1, 1);
      expect(shown()).toBe(side);
      stepThroughOpen(1, -1);
      expect(shown()).toBe(shell);
      stepThroughOpen(1, -1);
      expect(shown()).toBe(another);
    }
  });

  it('stay at the side on screen with nothing else open', () => {
    openChat();
    const terminal = openTerminal();
    stepThroughOpen(1, 1);
    expect(shown()).toBe(terminal);
  });
});

describe('what comes on screen once another tab closes', () => {
  it.each<[string, TabPhase]>([
    ['the terminal the person left', 'ready'],
    ['its chat once that terminal ended', 'exited'],
  ])('is %s', (_, phase) => {
    const [chat, terminal, shell] = [openChat(), openTerminal(), openShell()];
    look(terminal);
    look(shell);
    store().updateTab(terminal, { phase });
    closeTabByPerson(shell);
    expect(shown()).toBe(phase === 'exited' ? chat : terminal);
  });

  it('is no chat that closes as well', () => {
    const [chat, , terminal, shell] = [openChat(), openShell(), openTerminal(), openShell()];
    store().updateTab(terminal, { phase: 'exited' });
    look(terminal);
    look(shell);
    closeTabs([shell, chat]);
    expect(shown()).toBe(terminal);
  });

  it('is no chat that is about to close either', () => {
    const [chat, terminal, shell] = [openChat(), openTerminal(), openShell()];
    store().updateTab(terminal, { phase: 'exited' });
    look(terminal);
    look(shell);
    closeTabs([shell], [chat]);
    expect(shown()).toBe(terminal);
  });
});
