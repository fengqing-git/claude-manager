import { renderHook } from '@testing-library/react';
import { act } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import { liveHost } from '@/features/terminal/heldTestKit';
import {
  type TabPhase,
  type TerminalTab,
  useTerminalStore,
} from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import type { ChatHostRoleState } from '@/ipc/types';
import { SESSION } from '../viewer/fixtures/daemonLog';
import { isRecordGone, useRecordGone } from './goneRecords';

const CLIENT = { call: async () => null } as never;
const GONE = apiError('not_found', 'gone', { what: 'conversation', reference: SESSION });

let tabId = '';
const tab = () => useTerminalStore.getState().tabs[tabId] as TerminalTab;

function isGone(): boolean {
  const { result, unmount } = renderHook(() => useRecordGone(tab()));
  const told = result.current;
  // Gone before its tab is, which it reads.
  unmount();
  expect(isRecordGone(tab())).toBe(told);
  return told;
}

/** The tab's host, its terminal as given; none before its `claude` starts. */
function hold(state: ChatHostRoleState | null) {
  const terminal = state && { state, first: 0, next: 0, size: null, hasViewer: false };
  act(() => holdChatHost(tabId, liveHost({ id: tabId }, { engine: 'daemon', terminal }), CLIENT));
}

const phase = (name: TabPhase, error: TerminalTab['error'] = null) =>
  act(() => useTerminalStore.getState().updateTab(tabId, { phase: name, error }));

beforeEach(() => {
  tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', {
    chat: true,
    resume: SESSION,
  });
});

afterEach(() => {
  useTerminalStore.getState().closeAll();
  resetChatHosts();
});

describe('a conversation without a record', () => {
  it('is one its host’s terminal says so of, once the tab ended', () => {
    hold({ kind: 'failed', error: GONE });
    phase('ready');
    expect(isGone()).toBe(false);
    phase('exited');
    expect(isGone()).toBe(true);
  });

  it('is still said while it is tried again, until the next claude starts', () => {
    hold({ kind: 'failed', error: GONE });
    phase('exited');
    hold(null);
    expect(isGone()).toBe(true);
    hold({ kind: 'starting' });
    expect(isGone()).toBe(false);
    hold({ kind: 'exited', status: { code: 1 } });
    expect(isGone()).toBe(false);
  });

  it('is said by a terminal that is looked at only later, too', () => {
    phase('failed', GONE);
    expect(isGone()).toBe(true);
  });

  it('is no other failure, not even after one', () => {
    for (const error of [
      apiError('proxy_timeout', 'late'),
      apiError('engine_signed_out', 'signed out'),
      apiError('not_found', 'gone', { what: 'instance', reference: 'work' }),
      // The daemon does not know the conversation, which says nothing of its record.
      apiError('not_found', 'gone', { what: 'conversation', reference: '?' }),
    ]) {
      hold({ kind: 'failed', error });
      phase('exited');
      expect(isGone()).toBe(false);
      phase('failed', error);
      expect(isGone()).toBe(false);
    }
    // Tried again, it could not even start: that is what the tab says.
    hold({ kind: 'failed', error: GONE });
    hold(null);
    phase('failed', apiError('disconnected', 'gone'));
    expect(isGone()).toBe(false);
  });

  it('is forgotten with its tab', () => {
    hold({ kind: 'failed', error: GONE });
    phase('exited');
    const closed = tab();
    expect(isRecordGone(closed)).toBe(true);
    useTerminalStore.getState().closeTab(tabId);
    expect(isRecordGone(closed)).toBe(false);
  });
});
