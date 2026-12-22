import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatHostRoleState, ChatHostRoleStatus, ChatHostWait } from '@/ipc/types';
import { holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import { useStartWait, useStartWaits } from './startWait';
import { type TabPhase, useTerminalStore } from './terminalStore';

let tabId = '';

function role(waitsFor?: ChatHostWait, state: ChatHostRoleState = { kind: 'starting' }) {
  const status: ChatHostRoleStatus = { state, first: 0, next: 0, size: null, hasViewer: false };
  return waitsFor ? { ...status, waitsFor } : status;
}

/** What the tab's host says of its terminal, and of its bridge. */
function hear(terminal: ChatHostRoleStatus, bridge: ChatHostRoleStatus | null = null) {
  const host = liveHost({ id: tabId }, { terminal, bridge });
  act(() => holdChatHost(tabId, host, fakeClient().client));
}

const phase = (name: TabPhase) =>
  act(() => useTerminalStore.getState().updateTab(tabId, { phase: name }));
const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));
const said = () => renderHook(() => useStartWait(tabId)).result;

beforeEach(() => {
  vi.useFakeTimers();
  tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
});

afterEach(() => {
  useTerminalStore.getState().closeAll();
  resetChatHosts();
  vi.useRealTimers();
});

describe('what a starting tab waits for', () => {
  it('is said once that has taken ten seconds', () => {
    const wait = said();
    hear(role('conversations_moving'));
    pass(9999);
    expect(wait.current).toBeNull();
    pass(1);
    expect(wait.current).toBe('conversations_moving');
  });

  it('goes on counting as it changes to another one', () => {
    const wait = said();
    hear(role('conversations_moving'));
    pass(6000);
    hear(role('conversations_not_mounted'));
    pass(3999);
    expect(wait.current).toBeNull();
    pass(1);
    expect(wait.current).toBe('conversations_not_mounted');
    hear(role('conversations_moving'));
    expect(wait.current).toBe('conversations_moving');
  });

  it('is over when its host says no more of it, and counts anew the next time', () => {
    const wait = said();
    hear(role('conversations_not_mounted'));
    pass(10_000);
    hear(role());
    expect(wait.current).toBeNull();
    hear(role('conversations_not_mounted'));
    pass(9999);
    expect(wait.current).toBeNull();
    pass(1);
    expect(wait.current).toBe('conversations_not_mounted');
    hear(role(undefined, { kind: 'running' }));
    expect(wait.current).toBeNull();
  });

  it('counts from when it was heard, whether the tab was on screen or not', () => {
    hear(role('conversations_moving'));
    pass(7000);
    const wait = said();
    pass(2999);
    expect(wait.current).toBeNull();
    pass(1);
    expect(wait.current).toBe('conversations_moving');
    // Shown again, it is said at once.
    expect(said().current).toBe('conversations_moving');
  });

  it('is what its bridge waits for, too', () => {
    const wait = said();
    hear(role(undefined, { kind: 'running' }), role('conversations_not_mounted'));
    pass(10_000);
    expect(wait.current).toBe('conversations_not_mounted');
  });

  it('is forgotten as the tab ends, not what the next try is told before it connects', () => {
    hear(role('conversations_moving'));
    phase('exited');
    expect(useStartWaits.getState().tabs).toEqual({});
    hear(role('conversations_not_mounted'));
    phase('connecting');
    expect(useStartWaits.getState().tabs[tabId]?.kind).toBe('conversations_not_mounted');
    phase('failed');
    expect(useStartWaits.getState().tabs).toEqual({});
  });

  it('is forgotten with its tab, and leaves no timer behind', () => {
    const { unmount } = renderHook(() => useStartWait(tabId));
    hear(role('conversations_moving'));
    const running = vi.getTimerCount();
    unmount();
    expect(vi.getTimerCount()).toBe(running - 1);
    useTerminalStore.getState().closeTab(tabId);
    expect(useStartWaits.getState().tabs).toEqual({});
  });

  it('is known of a host that was found again before this had loaded', async () => {
    vi.useRealTimers();
    vi.resetModules();
    const hosts = await import('./chatHosts');
    const host = liveHost({ id: tabId }, { terminal: role('conversations_moving') });
    hosts.holdChatHost(tabId, host, fakeClient().client);
    const { useStartWaits: loaded } = await import('./startWait');
    expect(loaded.getState().tabs[tabId]?.kind).toBe('conversations_moving');
  });
});
