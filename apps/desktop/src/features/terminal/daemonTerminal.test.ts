import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatHost } from '@/ipc/types';
import { applyChatHostEvent, holdChatHost, releaseChatHost } from './chatHosts';
import { attachWhenStarted, forgetDaemonTerminal } from './daemonTerminal';
import { reattachTerminal } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({ reattachTerminal: vi.fn(async () => {}) }));

const INSTANCE = '11111111-2222-4333-8444-555555555555';
const TARGET = {} as never;
const CLIENT = { call: vi.fn() } as never;

function host(over: Partial<ChatHost> = {}): ChatHost {
  return {
    id: 'h1',
    instance: INSTANCE,
    cwd: '/work',
    record: {},
    revision: 1,
    appVersion: '0.1.0',
    state: { kind: 'live' },
    terminal: null,
    bridge: { state: { kind: 'running' }, first: 1, next: 4, size: null, hasViewer: false },
    engine: 'daemon',
    chat: { instance: INSTANCE, session: '33333333-2222-4333-8444-555555555555' },
    ...over,
  };
}

const terminal = {
  state: { kind: 'starting' as const },
  first: 0,
  next: 0,
  size: { cols: 100, rows: 30 },
  hasViewer: false,
};

const ENDED = { kind: 'ended', endedBy: 'exited' } as const;

let tabId = '';
const phase = () => useTerminalStore.getState().tabs[tabId]?.phase;

afterEach(() => {
  forgetDaemonTerminal(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
  vi.mocked(reattachTerminal).mockClear();
});

describe('the terminal pane of a tab on the daemon’s engine', () => {
  it('watches the terminal once `chatHost.changed` says the daemon started it', async () => {
    tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
    holdChatHost(tabId, host(), CLIENT);
    const attached = attachWhenStarted(tabId, TARGET, 'h1');
    await Promise.resolve();
    expect(reattachTerminal).not.toHaveBeenCalled();
    applyChatHostEvent({ event: 'chatHost.changed', data: host({ terminal }) } as never);
    await attached;
    expect(reattachTerminal).toHaveBeenCalledExactlyOnceWith(tabId, TARGET, 'h1');
  });

  const ended = { event: 'chatHost.changed', data: host({ state: ENDED }) };

  it.each([
    ['ended', ended],
    ['is gone', { event: 'chatHost.removed', data: { id: 'h1' } }],
  ])('gives up without watching once the host %s, and the tab ends', async (_how, event) => {
    tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
    holdChatHost(tabId, host(), CLIENT);
    const attached = attachWhenStarted(tabId, TARGET, 'h1');
    applyChatHostEvent(event as never);
    await attached;
    expect(reattachTerminal).not.toHaveBeenCalled();
    expect(phase()).toBe('exited');
  });

  it.each([
    ['says why when its account did not start', 'proxy_timeout', 'failed'],
    ['only ends when the start was called off', 'cancelled', 'exited'],
    ['only ends when its account was still stopping', 'busy', 'exited'],
  ] as const)('%s', async (_how, code, then) => {
    tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
    holdChatHost(tabId, host(), CLIENT);
    const attached = attachWhenStarted(tabId, TARGET, 'h1');
    const error = { code, message: code };
    const bridge = { state: { kind: 'failed' as const, error }, first: 1, next: 1, size: null };
    const data = host({ state: ENDED, bridge: { ...bridge, hasViewer: false } });
    applyChatHostEvent({ event: 'chatHost.changed', data } as never);
    await attached;
    expect(phase()).toBe(then);
    expect(useTerminalStore.getState().tabs[tabId]?.error ?? null).toEqual(
      then === 'failed' ? error : null,
    );
  });

  it.each([
    ['says why', 'proxy_timeout', 'failed'],
    ['only ends', 'cancelled', 'exited'],
  ] as const)('%s at once when its host ended before the tab came to watch it', async (...told) => {
    const [_how, code, then] = told;
    tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
    const state = { kind: 'failed' as const, error: { code, message: code } };
    const bridge = { state, first: 1, next: 1, size: null, hasViewer: false };
    holdChatHost(tabId, host({ state: ENDED, bridge }), CLIENT);
    await attachWhenStarted(tabId, TARGET, 'h1');
    expect(phase()).toBe(then);
    expect(useTerminalStore.getState().tabs[tabId]?.error?.code).toBe(
      then === 'failed' ? code : undefined,
    );
    expect(reattachTerminal).not.toHaveBeenCalled();
  });

  describe('how long it waits', () => {
    const MINUTE = 60_000;
    const bridge = (kind: 'starting' | 'running') => ({
      state: { kind },
      first: 1,
      next: 1,
      size: null,
      hasViewer: false,
    });
    const hear = (over: Partial<ChatHost>) =>
      applyChatHostEvent({ event: 'chatHost.changed', data: host(over) } as never);

    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => void vi.useRealTimers());

    it('is not counted while its account starts or its conversations move', async () => {
      tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
      holdChatHost(tabId, host({ bridge: null }), CLIENT);
      const attached = attachWhenStarted(tabId, TARGET, 'h1');
      await vi.advanceTimersByTimeAsync(MINUTE);
      hear({ bridge: bridge('starting') });
      await vi.advanceTimersByTimeAsync(30 * MINUTE);
      expect(phase()).toBe('connecting');
      hear({ bridge: bridge('running') });
      await vi.advanceTimersByTimeAsync(2 * MINUTE);
      hear({ bridge: bridge('running'), terminal });
      await attached;
      expect(reattachTerminal).toHaveBeenCalledExactlyOnceWith(tabId, TARGET, 'h1');
    });

    it('is three minutes once its bridge runs, whatever is said of it meanwhile', async () => {
      tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
      holdChatHost(tabId, host({ bridge: bridge('starting') }), CLIENT);
      const attached = attachWhenStarted(tabId, TARGET, 'h1');
      await vi.advanceTimersByTimeAsync(10 * MINUTE);
      hear({ bridge: bridge('running') });
      await vi.advanceTimersByTimeAsync(2 * MINUTE);
      hear({ bridge: bridge('running'), revision: 2 });
      await vi.advanceTimersByTimeAsync(MINUTE - 1);
      expect(phase()).toBe('connecting');
      await vi.advanceTimersByTimeAsync(1);
      await attached;
      expect(phase()).toBe('exited');
      expect(reattachTerminal).not.toHaveBeenCalled();
      expect(vi.getTimerCount()).toBe(0);
    });
  });

  it('leaves a tab be that goes on in another host by then', async () => {
    tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
    holdChatHost(tabId, host(), CLIENT);
    const attached = attachWhenStarted(tabId, TARGET, 'h1');
    holdChatHost(tabId, host({ id: 'h2' }), CLIENT);
    applyChatHostEvent(ended as never);
    await attached;
    expect(phase()).toBe('connecting');
  });
});
