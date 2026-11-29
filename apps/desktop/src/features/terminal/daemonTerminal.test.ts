import { afterEach, describe, expect, it, vi } from 'vitest';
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

let tabId = '';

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

  it('gives up without watching once the host ended', async () => {
    tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
    holdChatHost(tabId, host(), CLIENT);
    const attached = attachWhenStarted(tabId, TARGET, 'h1');
    const ended = host({ state: { kind: 'ended', endedBy: 'exited' } });
    applyChatHostEvent({ event: 'chatHost.changed', data: ended } as never);
    await attached;
    expect(reattachTerminal).not.toHaveBeenCalled();
  });
});
