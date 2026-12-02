import { renderHook } from '@testing-library/react';
import { act } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { apiError } from '@/ipc/errors';
import type { ChatHost, ChatHostRoleState } from '@/ipc/types';
import { holdChatHost, releaseChatHost } from './chatHosts';
import { useEngineRefusal, useHostRefusals } from './hostRefusal';
import { useTerminalStore } from './terminalStore';

const CLIENT = { call: async () => null } as never;
const REFUSED = apiError('engine_not_authorized', 'no', { engine: 'desktop' });

function host(state: ChatHostRoleState | null): ChatHost {
  return {
    id: 'h1',
    instance: '0194e3a0-0000-7000-8000-000000000001',
    cwd: '/work',
    record: {},
    revision: 1,
    appVersion: '0.1.0',
    state: { kind: 'live' },
    terminal: state && { state, first: 0, next: 0, size: null, hasViewer: false },
    bridge: null,
    engine: 'daemon',
    chat: null,
  };
}

let tabId = '';
const tab = () => useTerminalStore.getState().tabs[tabId] ?? null;
const refusal = () => renderHook(() => useEngineRefusal(tab())).result.current;
const hold = (state: ChatHostRoleState | null) =>
  act(() => holdChatHost(tabId, host(state), CLIENT));
const phase = (name: 'connecting' | 'ready' | 'exited' | 'failed') =>
  useTerminalStore.getState().updateTab(tabId, { phase: name });

beforeEach(() => {
  tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
});

afterEach(() => {
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
  useHostRefusals.setState({ tabs: {} });
});

describe('the sign-in a chat tab waits for', () => {
  it('is what its host’s terminal failed with, once the tab has ended', () => {
    hold({ kind: 'failed', error: REFUSED });
    phase('ready');
    expect(refusal()).toBeNull();
    phase('exited');
    expect(refusal()).toEqual(REFUSED);
    phase('failed');
    expect(refusal()).toEqual(REFUSED);
  });

  it('is gone as the tab starts again, and once another host’s terminal runs', () => {
    hold({ kind: 'failed', error: REFUSED });
    phase('connecting');
    expect(refusal()).toBeNull();
    phase('exited');
    hold(null);
    expect(refusal()).toBeNull();
    hold({ kind: 'failed', error: REFUSED });
    expect(refusal()).toEqual(REFUSED);
    hold({ kind: 'running' });
    expect(refusal()).toBeNull();
  });

  it('is not any other failure', () => {
    hold({ kind: 'failed', error: apiError('proxy_timeout', 'late') });
    phase('exited');
    expect(refusal()).toBeNull();
  });

  it('is the tab’s own error when the start itself was refused', () => {
    useTerminalStore.getState().updateTab(tabId, { phase: 'failed', error: REFUSED });
    expect(refusal()).toEqual(REFUSED);
  });

  it('is forgotten with the tab, and is never a shell’s', () => {
    hold({ kind: 'failed', error: REFUSED });
    useTerminalStore.getState().closeTab(tabId);
    expect(useHostRefusals.getState().tabs).toEqual({});
    const shell = useTerminalStore.getState().openTab(2, 'shell', '/work');
    useTerminalStore.getState().updateTab(shell, { phase: 'failed', error: REFUSED });
    const opened = useTerminalStore.getState().tabs[shell] ?? null;
    expect(renderHook(() => useEngineRefusal(opened)).result.current).toBeNull();
    useTerminalStore.getState().closeTab(shell);
  });
});
