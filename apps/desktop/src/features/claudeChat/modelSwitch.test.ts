import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TerminalHandlers } from '@/ipc/client';
import { forgetChat, startChatBridge } from './bridgeSession';
import { useChatStore } from './chatStore';
import { isModelOf, switchModel } from './modelSwitch';
import { forgetFolderPrefs, readFolderPrefs } from './prefs/folderPrefs';

const terminal = vi.hoisted(() => ({ screen: '', input: [] as string[] }));

vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  readTerminalTail: () => terminal.screen,
  inputTerminal: (_tabId: string, data: string) => terminal.input.push(data),
}));

const TAB = 'tab-1';
const READY = { type: 'ready', pluginDir: '/p', rendezvous: '/r.json', cli: '2.1.326' };

/** A chat tab whose plugin said hello on `model`; `say` plays the bridge. */
async function open(model = 'claude-opus-5-5') {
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
  say({ type: 'hello', protocol: 2, cli: '2.1.326', model });
  const commands = () => written.map((line) => JSON.parse(line));
  return {
    say,
    switches: () => commands().filter((command) => command.type === 'switch_model'),
    /** The plugin answers the last switch: the model in force afterwards, and the CLI's words. */
    answer(now: string | null, text = '', extra: Record<string, unknown> = {}) {
      const asked = commands()
        .filter((command) => command.type === 'switch_model')
        .at(-1);
      say({
        type: 'event',
        event: { kind: 'model', requestId: asked?.requestId, model: now, text, ...extra },
      });
    },
  };
}

const chat = () => useChatStore.getState().chats[TAB];

afterEach(() => {
  terminal.screen = '';
  terminal.input = [];
  vi.useRealTimers();
  forgetChat(TAB);
  forgetFolderPrefs();
});

describe('switchModel', () => {
  it('says when the switch let the warm prompt cache go, which the CLI no longer asks about', async () => {
    const bridge = await open();
    const switching = switchModel(TAB, 'sonnet');
    bridge.answer('claude-sonnet-5-5', 'Set model to `Sonnet 5.5`', { isCacheWarm: true });
    await expect(switching).resolves.toEqual({ status: 'done', isReread: true });
    expect(terminal.input).toEqual([]);
  });

  it('shows the terminal when a hook still has the CLI ask, and answers nothing itself', async () => {
    vi.useFakeTimers();
    const bridge = await open();
    const switching = switchModel(TAB, 'sonnet');
    terminal.screen = [
      ' Switch model?',
      ' ❯ 1. Yes, switch to Sonnet 5.5',
      '   2. No, go back',
      ' Enter to confirm · Esc to cancel',
    ].join('\n');
    await vi.advanceTimersByTimeAsync(150);
    expect(useChatStore.getState().chats[TAB]?.pane).toBe('terminal');
    expect(terminal.input).toEqual([]);
    bridge.answer('claude-sonnet-5-5');
    await expect(switching).resolves.toEqual({ status: 'done' });
  });

  it('asks the CLI for /model, shows the pick meanwhile, and keeps it once the CLI runs it', async () => {
    const bridge = await open();
    const switching = switchModel(TAB, 'sonnet');
    expect(bridge.switches()).toEqual([
      { type: 'switch_model', model: 'sonnet', requestId: expect.stringMatching(/^m-/) },
    ]);
    expect(chat()).toMatchObject({ model: 'claude-opus-5-5', switchingModel: 'sonnet' });

    // As the CLI does: the switch is told first, then the answer.
    bridge.say({
      type: 'event',
      event: { kind: 'model', requestId: null, model: 'claude-sonnet-5-5', text: '' },
    });
    bridge.answer('claude-sonnet-5-5', 'Set model to `Sonnet 5.5`');
    await expect(switching).resolves.toEqual({ status: 'done' });
    // A tab started from this one starts on the pick as spelled here.
    expect(chat()).toMatchObject({
      model: 'claude-sonnet-5-5',
      switchingModel: null,
      pickedModel: 'sonnet',
    });
    // `/model` keeps the CLI's own default, so the folder keeps no model of its own.
    expect(readFolderPrefs('account', '/work').model).toBeNull();
  });

  it('says what the CLI said when it kept the model, and goes back to it', async () => {
    const bridge = await open();
    const switching = switchModel(TAB, 'claude-opus-4-8');
    bridge.answer(
      'claude-opus-5-5',
      'API error: 503 no channel for claude-opus-4-8 (request id: 2026111710) · model not changed',
    );
    await expect(switching).resolves.toEqual({
      status: 'failed',
      refusal: 'API error: 503 no channel for claude-opus-4-8 · model not changed',
    });
    expect(chat()).toMatchObject({
      model: 'claude-opus-5-5',
      switchingModel: null,
      pickedModel: null,
    });
    expect(readFolderPrefs('account', '/work').model).toBeNull();
  });

  it('says the CLI has not answered, and follows the switch should it come later', async () => {
    vi.useFakeTimers();
    const bridge = await open();
    const switching = switchModel(TAB, 'haiku');
    await vi.advanceTimersByTimeAsync(30_000);
    await expect(switching).resolves.toEqual({ status: 'unconfirmed' });
    expect(chat()?.switchingModel).toBeNull();
    bridge.say({
      type: 'event',
      event: { kind: 'model', requestId: null, model: 'claude-haiku-5-5', text: '' },
    });
    expect(chat()?.model).toBe('claude-haiku-5-5');
    expect(chat()?.pickedModel).toBeNull();
  });

  it('turns a second switch away while one is under way', async () => {
    const bridge = await open();
    const first = switchModel(TAB, 'sonnet');
    await expect(switchModel(TAB, 'haiku')).resolves.toEqual({ status: 'busy' });
    expect(bridge.switches()).toHaveLength(1);
    bridge.answer('claude-sonnet-5-5');
    await expect(first).resolves.toEqual({ status: 'done' });
  });

  it('sends nothing the CLI would read as more than a model', async () => {
    const bridge = await open();
    for (const value of ['--dangerously-skip-permissions', 'sonnet; rm -rf ~', '', 'a b']) {
      await expect(switchModel(TAB, value)).resolves.toEqual({ status: 'failed', refusal: null });
    }
    expect(bridge.switches()).toEqual([]);
  });

  it('is refused in a tab without an active chat', async () => {
    await expect(switchModel('no-such-tab', 'sonnet')).resolves.toEqual({
      status: 'failed',
      refusal: null,
    });
  });
});

describe('isModelOf', () => {
  it('takes an alias for its family and an id for itself', () => {
    expect(isModelOf('claude-sonnet-5-5', 'sonnet')).toBe(true);
    expect(isModelOf('claude-sonnet-5-5[1m]', 'sonnet')).toBe(true);
    expect(isModelOf('claude-fable-5-2', 'fable')).toBe(true);
    expect(isModelOf('claude-opus-4-8', 'claude-opus-4-8')).toBe(true);
    expect(isModelOf('claude-opus-5-5', 'sonnet')).toBe(false);
    expect(isModelOf('claude-opus-5-5', 'claude-opus-4-8')).toBe(false);
    expect(isModelOf('claude-opus-5-5', 'claude-opus-5')).toBe(false);
  });
});
