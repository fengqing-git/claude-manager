import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TerminalHandlers } from '@/ipc/client';
import { forgetChat, startChatBridge } from './bridgeSession';
import { useChatStore } from './chatStore';
import { switchEffort } from './effortSwitch';
import { forgetFolderPrefs, readFolderPrefs } from './prefs/folderPrefs';

const terminal = vi.hoisted(() => ({
  screen: '',
  input: [] as string[],
  onRead: (() => {}) as () => void,
}));

vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  readTerminalTail: () => {
    terminal.onRead();
    return terminal.screen;
  },
  inputTerminal: (_tabId: string, data: string) => terminal.input.push(data),
}));

const TAB = 'tab-1';
const READY = { type: 'ready', pluginDir: '/p', rendezvous: '/r.json', cli: '2.1.326' };

/** A chat tab started at Extra whose plugin said hello; `say` plays the bridge. */
async function open() {
  let handlers: TerminalHandlers | undefined;
  const written: string[] = [];
  const client = {
    attachTerminal(_params: unknown, taken: TerminalHandlers) {
      handlers = taken;
      return {
        write: (data: string | Uint8Array) => written.push(String(data)),
        pasteImage: async () => {},
        captureClipboardImage: async () => null,
        resize() {},
        ack() {},
        close() {},
      };
    },
  };
  const say = (message: unknown) =>
    handlers?.onData(new TextEncoder().encode(`${JSON.stringify(message)}\n`));
  const args = startChatBridge(TAB, { client, instance: 'account' }, '/work');
  say(READY);
  await args;
  say({ type: 'hello', protocol: 2, cli: '2.1.326', model: 'claude-haiku-5-5', effort: null });
  const switches = () =>
    written.map((line) => JSON.parse(line)).filter((command) => command.type === 'switch_effort');
  return {
    say,
    switches,
    /** The plugin answers the last switch: the level the CLI set, and its words. */
    answer(level: string | null, text = '') {
      say({
        type: 'event',
        event: { kind: 'effort', requestId: switches().at(-1)?.requestId, level, text },
      });
    },
  };
}

const chat = () => useChatStore.getState().chats[TAB];

afterEach(() => {
  terminal.onRead = () => {};
  terminal.screen = '';
  terminal.input = [];
  vi.useRealTimers();
  forgetChat(TAB);
  forgetFolderPrefs();
});

describe('switchEffort', () => {
  it('asks the CLI for /effort, shows the pick meanwhile, and keeps it once the CLI set it', async () => {
    const bridge = await open();
    expect(chat()).toMatchObject({ effort: 'xhigh', switchingEffort: null });
    const switching = switchEffort(TAB, 'max');
    expect(bridge.switches()).toEqual([
      { type: 'switch_effort', level: 'max', requestId: expect.stringMatching(/^m-/) },
    ]);
    expect(chat()).toMatchObject({ effort: 'xhigh', switchingEffort: 'max' });

    bridge.answer('max', 'Set effort level to max (this session only): Maximum capability');
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(chat()).toMatchObject({ effort: 'max', switchingEffort: null });
    expect(readFolderPrefs('account', '/work').effort).toBe('max');
  });

  it('says what the CLI said when it set no level, and keeps the one in force', async () => {
    const bridge = await open();
    const switching = switchEffort(TAB, 'low');
    bridge.answer(null, 'Unknown option: low. Options: medium, high');
    await expect(switching).resolves.toEqual({
      status: 'failed',
      refusal: 'Unknown option: low. Options: medium, high',
    });
    expect(chat()).toMatchObject({ effort: 'xhigh', switchingEffort: null });
    expect(readFolderPrefs('account', '/work').effort).toBeNull();
  });

  it('answers the CLI’s confirmation in the terminal, and says the next reply reads it all', async () => {
    vi.useFakeTimers();
    const bridge = await open();
    const switching = switchEffort(TAB, 'low');
    terminal.screen = [
      ' Change effort level?',
      ' ❯ 1. Yes, switch to low',
      '   2. No, go back',
      ' Enter to confirm · Esc to cancel',
    ].join('\n');
    await vi.advanceTimersByTimeAsync(150);
    expect(terminal.input).toEqual(['1']);
    terminal.screen = '❯ ';
    bridge.answer('low', 'Set effort level to low (saved as your default for new sessions)');
    await expect(switching).resolves.toEqual({ status: 'done', isReread: true });
  });

  it('reads the terminal only once the request is out, and leaves an open dialog alone', async () => {
    vi.useFakeTimers();
    const bridge = await open();
    // A dialog already showing, or quoted where Claude Code would draw one, is not this switch's.
    terminal.screen = [
      ' Change effort level?',
      ' ❯ 1. Yes, switch to low',
      '   2. No, go back',
      ' Enter to confirm · Esc to cancel',
    ].join('\n');
    const sentAtRead: number[] = [];
    terminal.onRead = () => sentAtRead.push(bridge.switches().length);
    const switching = switchEffort(TAB, 'low');
    await vi.advanceTimersByTimeAsync(1000);
    expect(sentAtRead.length).toBeGreaterThan(0);
    expect(sentAtRead.every((count) => count === 1)).toBe(true);
    expect(terminal.input).toEqual([]);
    bridge.answer('low', 'Set effort level to low (saved as your default for new sessions)');
    await expect(switching).resolves.toEqual({ status: 'done' });
    terminal.onRead = () => {};
  });

  it('sends no keys when the CLI asks nothing', async () => {
    const bridge = await open();
    const switching = switchEffort(TAB, 'high');
    bridge.answer('high', 'Set effort level to high (saved as your default for new sessions)');
    await expect(switching).resolves.toEqual({ status: 'done' });
    expect(terminal.input).toEqual([]);
  });

  it('takes neither a level nor words for a refusal: the CLI may yet have set it', async () => {
    const bridge = await open();
    const switching = switchEffort(TAB, 'medium');
    bridge.answer(null);
    await expect(switching).resolves.toEqual({ status: 'unconfirmed' });
  });

  it('says the CLI has not answered, and follows the level should it come later', async () => {
    vi.useFakeTimers();
    const bridge = await open();
    const switching = switchEffort(TAB, 'high');
    await vi.advanceTimersByTimeAsync(30_000);
    await expect(switching).resolves.toEqual({ status: 'unconfirmed' });
    expect(chat()?.switchingEffort).toBeNull();
    bridge.say({
      type: 'event',
      event: { kind: 'effort', requestId: null, level: 'high', text: '' },
    });
    expect(chat()?.effort).toBe('high');
  });

  it('turns a second switch away while one is under way', async () => {
    const bridge = await open();
    const first = switchEffort(TAB, 'low');
    await expect(switchEffort(TAB, 'high')).resolves.toEqual({ status: 'busy' });
    expect(bridge.switches()).toHaveLength(1);
    bridge.answer('low', 'Set effort level to low (saved as your default for new sessions)');
    await expect(first).resolves.toEqual({ status: 'done' });
  });

  it('sends nothing but the menu’s levels', async () => {
    const bridge = await open();
    for (const level of ['auto', 'ultracode on', '--max', '']) {
      await expect(switchEffort(TAB, level)).resolves.toEqual({ status: 'failed', refusal: null });
    }
    expect(bridge.switches()).toEqual([]);
  });
});
