import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { takeHandover } from './branch/handover';
import type { ChatItem, ChatMode } from './chatModel';
import { useChatStore } from './chatStore';
import { switchMode, syncMode } from './modeControl';
import { forgetFolderPrefs, readFolderPrefs } from './prefs/folderPrefs';

type CliMode = ChatMode;

const cli = vi.hoisted(() => ({
  cycle: [] as string[],
  at: 0,
  isReadable: true,
  lagMs: 0,
  ignoresKeys: false,
  presses: 0,
}));

const LABELS: Record<CliMode, string> = {
  default: '⏸ manual mode on · ? for shortcuts',
  acceptEdits: '⏵⏵ accept edits on (shift+tab to cycle)',
  plan: '⏸ plan mode on (shift+tab to cycle)',
  auto: '⏵⏵ auto mode on (shift+tab to cycle) · ← for agents',
  bypass: '⏵⏵ bypass permissions on (shift+tab to cycle)',
};
const RULE = '─'.repeat(60);

vi.mock('@/features/terminal/terminalRegistry', () => ({
  readTerminalTail: () => {
    if (!cli.isReadable) return '';
    const mode = cli.cycle[cli.at] as CliMode;
    return [RULE, '❯ ', RULE, `  ${LABELS[mode]}`].join('\n');
  },
  inputTerminal: (_tabId: string, data: string) => {
    if (data !== '\u001b[Z') return;
    cli.presses += 1;
    if (cli.ignoresKeys) return;
    const advance = () => {
      cli.at = (cli.at + 1) % cli.cycle.length;
    };
    if (cli.lagMs) window.setTimeout(advance, cli.lagMs);
    else advance();
  },
}));
vi.mock('./bridgeSession', async (original) => ({
  ...(await original<typeof import('./bridgeSession')>()),
  tabFolder: () => ({ instance: 'account', cwd: '/work' }),
}));
vi.mock('@/features/terminal/tabActions', async () => {
  const { useTerminalStore: tabs } = await import('@/features/terminal/terminalStore');
  return { closeTab: (id: string) => tabs.getState().closeTab(id) };
});

let TAB = '';
const SESSION = 'session-1';
const mode = () => useChatStore.getState().chats[TAB]?.mode;
const tabs = () => useTerminalStore.getState().order[1] ?? [];
const tab = (id: string) => useTerminalStore.getState().tabs[id];

function open(launched?: ChatMode) {
  TAB = useTerminalStore
    .getState()
    .openTab(1, 'claude', '/work', { chat: true, ...(launched ? { mode: launched } : {}) });
  const store = useChatStore.getState();
  store.begin(TAB);
  store.activate(TAB, '2.1.325', 'claude-opus-5-5', 'medium', SESSION);
  if (launched) store.setMode(TAB, launched);
}

function sent() {
  const user: ChatItem = { kind: 'user', id: 'user-1', text: 'hi', images: [] };
  useChatStore.setState((state) => {
    const chat = state.chats[TAB];
    return chat ? { chats: { ...state.chats, [TAB]: { ...chat, items: [user] } } } : state;
  });
}
const currentCliMode = () => cli.cycle[cli.at];

async function settle<T>(result: Promise<T>): Promise<T> {
  await vi.advanceTimersByTimeAsync(20_000);
  return result;
}

beforeEach(() => {
  vi.useFakeTimers();
  Object.assign(cli, {
    cycle: ['auto', 'default', 'acceptEdits', 'plan'],
    at: 0,
    isReadable: true,
    lagMs: 0,
    ignoresKeys: false,
    presses: 0,
  });
  open();
});

afterEach(() => {
  useTerminalStore.getState().closeAll();
  forgetFolderPrefs();
  vi.useRealTimers();
});

describe('switchMode', () => {
  it('walks the cycle to the target, one press per step', async () => {
    expect(await settle(switchMode(TAB, 'acceptEdits'))).toBe('done');
    expect(cli.presses).toBe(2);
    expect(currentCliMode()).toBe('acceptEdits');
    expect(mode()).toBe('acceptEdits');
  });

  it('waits for a slow redraw instead of pressing again', async () => {
    cli.lagMs = 400;
    expect(await settle(switchMode(TAB, 'plan'))).toBe('done');
    expect(cli.presses).toBe(3);
    expect(currentCliMode()).toBe('plan');
  });

  it('presses nothing while the footer cannot be read', async () => {
    cli.isReadable = false;
    useChatStore.getState().setMode(TAB, 'plan');
    expect(await settle(switchMode(TAB, 'acceptEdits'))).toBe('failed');
    expect(cli.presses).toBe(0);
    expect(mode()).toBe('plan');
  });

  it('stops after one press when the key changes nothing', async () => {
    cli.ignoresKeys = true;
    expect(await settle(switchMode(TAB, 'acceptEdits'))).toBe('failed');
    expect(cli.presses).toBe(1);
    expect(mode()).toBe('auto');
  });

  it('stops back where it started when the target is not in the cycle', async () => {
    cli.cycle = ['default', 'acceptEdits', 'plan'];
    expect(await settle(switchMode(TAB, 'auto'))).toBe('failed');
    expect(cli.presses).toBe(3);
    expect(currentCliMode()).toBe('default');
    expect(mode()).toBe('default');
  });
});

describe('full access', () => {
  it('starts the conversation again with full access, in the same place', async () => {
    sent();
    const old = TAB;
    const draft = { text: 'next question', images: [] };
    expect(await settle(switchMode(old, 'bypass', draft))).toBe('done');
    expect(cli.presses).toBe(0);
    const [opened] = tabs();
    expect(tabs()).toHaveLength(1);
    expect(opened).not.toBe(old);
    expect(tab(opened ?? '')).toMatchObject({ mode: 'bypass', resume: SESSION, chat: true });
    expect(takeHandover(opened ?? '')).toEqual({ text: 'next question', saved: null, waiting: [] });
  });

  it('starts fresh when nothing was sent yet, since the CLI has no file to resume', async () => {
    expect(await settle(switchMode(TAB, 'bypass'))).toBe('done');
    const [opened] = tabs();
    expect(tab(opened ?? '')?.resume).toBeUndefined();
    expect(takeHandover(opened ?? '')).toBeNull();
  });

  it('takes what still waits to be sent along, ahead of the draft', async () => {
    sent();
    const photo = new Blob(['png'], { type: 'image/png' });
    useChatStore.getState().updateWaiting(TAB, () => [
      {
        id: 'q1',
        text: 'see this',
        images: [{ id: 'p', ext: 'png', preview: 'blob:p', file: photo }],
        state: 'failed',
      },
      { id: 'q2', text: 'and this', images: [], state: 'waiting' },
    ]);
    const draft = { text: 'next question', images: [] };
    expect(await settle(switchMode(TAB, 'bypass', draft))).toBe('done');
    const [opened] = tabs();
    expect(takeHandover(opened ?? '')).toEqual({
      text: 'see this\n\nand this\n\nnext question',
      saved: null,
      waiting: [photo],
    });
  });

  it('waits while a prompt handed over has not started its turn', async () => {
    sent();
    useChatStore.getState().setAwaitingTurn(TAB, true);
    expect(await settle(switchMode(TAB, 'bypass'))).toBe('busy');
    expect(tabs()).toEqual([TAB]);
  });

  it('makes a fork again from its original while nothing new was said in it', async () => {
    useTerminalStore.getState().closeAll();
    TAB = useTerminalStore
      .getState()
      .openTab(1, 'claude', '/work', { chat: true, resume: 'original', fork: true });
    const store = useChatStore.getState();
    store.begin(TAB);
    store.activate(TAB, '2.1.319', 'claude-opus-5-5', 'medium', SESSION);
    // The past it shows came from the original.
    const past: ChatItem = { kind: 'user', id: 'history-0', text: 'old', images: [] };
    useChatStore.setState((state) => {
      const chat = state.chats[TAB];
      return chat ? { chats: { ...state.chats, [TAB]: { ...chat, items: [past] } } } : state;
    });
    expect(await settle(switchMode(TAB, 'bypass'))).toBe('done');
    const [opened] = tabs();
    expect(tab(opened ?? '')).toMatchObject({ resume: 'original', fork: true, mode: 'bypass' });
  });

  it('takes up the fork itself once something was said in it', async () => {
    useTerminalStore.getState().closeAll();
    TAB = useTerminalStore
      .getState()
      .openTab(1, 'claude', '/work', { chat: true, resume: 'original', fork: true });
    const store = useChatStore.getState();
    store.begin(TAB);
    store.activate(TAB, '2.1.319', 'claude-opus-5-5', 'medium', SESSION);
    sent();
    expect(await settle(switchMode(TAB, 'bypass'))).toBe('done');
    const [opened] = tabs();
    expect(tab(opened ?? '')).toMatchObject({ resume: SESSION, mode: 'bypass' });
    expect(tab(opened ?? '')?.fork).toBeUndefined();
  });

  it('waits for a running turn to end', async () => {
    sent();
    useChatStore.setState((state) => {
      const chat = state.chats[TAB];
      return chat ? { chats: { ...state.chats, [TAB]: { ...chat, isRunning: true } } } : state;
    });
    expect(await settle(switchMode(TAB, 'bypass'))).toBe('busy');
    expect(tabs()).toEqual([TAB]);
  });

  it('leaves full access by starting again in the mode picked', async () => {
    useTerminalStore.getState().closeAll();
    open('bypass');
    sent();
    expect(await settle(switchMode(TAB, 'acceptEdits'))).toBe('done');
    expect(cli.presses).toBe(0);
    const [opened] = tabs();
    expect(tab(opened ?? '')).toMatchObject({ mode: 'acceptEdits', resume: SESSION });
  });

  it('walks back to full access inside a tab that started with it', async () => {
    useTerminalStore.getState().closeAll();
    open('bypass');
    cli.cycle = ['plan', 'bypass', 'auto', 'default', 'acceptEdits'];
    expect(await settle(switchMode(TAB, 'bypass'))).toBe('done');
    expect(cli.presses).toBe(1);
    expect(tabs()).toEqual([TAB]);
  });
});

describe('the mode a folder remembers', () => {
  const remembered = () => readFolderPrefs('account', '/work').mode;

  it('is the one the person last switched to', async () => {
    await settle(switchMode(TAB, 'acceptEdits'));
    expect(remembered()).toBe('acceptEdits');
    await settle(switchMode(TAB, 'default'));
    expect(remembered()).toBe('default');
  });

  it('is never plan mode or full access', async () => {
    await settle(switchMode(TAB, 'auto'));
    await settle(switchMode(TAB, 'plan'));
    expect(remembered()).toBe('auto');
    await settle(switchMode(TAB, 'bypass'));
    expect(remembered()).toBe('auto');
  });

  it('is kept before a tab leaves full access by starting again', async () => {
    useTerminalStore.getState().closeAll();
    open('bypass');
    await settle(switchMode(TAB, 'default'));
    expect(remembered()).toBe('default');
  });

  it('is not what the footer happens to show', () => {
    cli.at = 2;
    syncMode(TAB);
    expect(remembered()).toBeNull();
  });
});

describe('syncMode', () => {
  it('takes the mode the footer shows', () => {
    cli.at = 3;
    syncMode(TAB);
    expect(mode()).toBe('plan');
  });

  it('reads full access from the footer too', () => {
    cli.cycle = ['bypass'];
    syncMode(TAB);
    expect(mode()).toBe('bypass');
  });

  it('keeps the shown mode while the footer cannot be read', () => {
    useChatStore.getState().setMode(TAB, 'acceptEdits');
    cli.isReadable = false;
    syncMode(TAB);
    expect(mode()).toBe('acceptEdits');
  });
});
