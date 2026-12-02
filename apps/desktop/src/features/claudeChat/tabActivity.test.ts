import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { type ChatItem, type ChatState, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { patchChat, showChat } from './chatTestKit';
import { tabActivityOf, useTabActivity } from './tabActivity';

const ACTIVE: ChatState = { ...INITIAL_CHAT, phase: 'active', pane: 'chat' };
const RUNNING: ChatState = { ...ACTIVE, isRunning: true };
const CARD: ChatItem = {
  kind: 'request',
  id: 'request-1',
  request: 'permission',
  tool: 'Bash',
  input: {},
  canRemember: false,
  state: 'pending',
  summary: '',
  suggestions: [],
};

describe('tabActivityOf', () => {
  it('says nothing for a tab whose chat is not up', () => {
    expect(tabActivityOf(undefined)).toBeNull();
    expect(tabActivityOf({ ...RUNNING, phase: 'waiting' })).toBeNull();
    expect(tabActivityOf(ACTIVE)).toBeNull();
  });

  it('puts a waiting card, then work, then an unseen end first', () => {
    expect(tabActivityOf({ ...RUNNING, items: [CARD] })).toBe('waiting');
    expect(tabActivityOf(RUNNING)).toBe('working');
    expect(tabActivityOf({ ...ACTIVE, awaitingTurn: true })).toBe('working');
    expect(tabActivityOf({ ...ACTIVE, hasUnseenEnd: true })).toBe('unseen');
    // An end not yet seen waits behind a card the next turn shows.
    expect(tabActivityOf({ ...RUNNING, hasUnseenEnd: true, items: [CARD] })).toBe('waiting');
  });

  it('counts Claude waiting in the terminal as waiting for the person', () => {
    const attention = { reason: 'question' as const, message: '' };
    expect(tabActivityOf({ ...RUNNING, attention })).toBe('waiting');
  });

  it('no longer waits once the card is answered', () => {
    expect(tabActivityOf({ ...RUNNING, items: [{ ...CARD, state: 'moved' }] })).toBe('working');
  });
});

describe('useTabActivity', () => {
  let tabIds: string[] = [];

  function openTab(): string {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
    tabIds.push(tabId);
    showChat(tabId);
    return tabId;
  }

  afterEach(() => {
    for (const tabId of tabIds) {
      useChatStore.getState().remove(tabId);
      useTerminalStore.getState().closeTab(tabId);
    }
    tabIds = [];
  });

  it('shows the unseen end on a tab that is not selected', () => {
    const background = openTab();
    const selected = openTab();
    useTerminalStore.getState().activateTab(1, selected);
    for (const tabId of [background, selected]) patchChat(tabId, { hasUnseenEnd: true });
    const marks = renderHook(() => [useTabActivity(background), useTabActivity(selected)]);
    expect(marks.result.current).toEqual(['unseen', null]);
  });

  it('shows work and waiting on the selected tab too', () => {
    const tabId = openTab();
    useTerminalStore.getState().activateTab(1, tabId);
    const mark = renderHook(() => useTabActivity(tabId));
    act(() => patchChat(tabId, { isRunning: true }));
    expect(mark.result.current).toBe('working');
    act(() => patchChat(tabId, { items: [CARD] }));
    expect(mark.result.current).toBe('waiting');
  });
});
