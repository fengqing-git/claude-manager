import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { applyBridgeMessage, type ChatState, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import type { BridgeMessage, ChatEvent } from './protocol';
import { markSeen, tabActivityOf, useTabActivity } from './tabActivity';

const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });
const ACTIVE: ChatState = { ...INITIAL_CHAT, phase: 'active', pane: 'chat' };
const play = (messages: BridgeMessage[], from = ACTIVE) =>
  messages.reduce(applyBridgeMessage, from);

const START = event({ kind: 'turn_start', turn: 't' });
const END = event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' });
const ASK: BridgeMessage = {
  type: 'permission',
  id: '1',
  kind: 'permission',
  tool: 'Bash',
  input: {},
  canRemember: false,
};

describe('tabActivityOf', () => {
  it('says nothing for a tab whose chat is not up', () => {
    expect(tabActivityOf(undefined)).toBeNull();
    expect(tabActivityOf({ ...play([START]), phase: 'waiting' })).toBeNull();
    expect(tabActivityOf(ACTIVE)).toBeNull();
  });

  it('puts a waiting card, then work, then an unseen end first', () => {
    expect(tabActivityOf(play([START, ASK]))).toBe('waiting');
    expect(tabActivityOf(play([START]))).toBe('working');
    expect(tabActivityOf({ ...ACTIVE, awaitingTurn: true })).toBe('working');
    expect(tabActivityOf(play([START, END]))).toBe('unseen');
    // An end not yet seen waits behind a card the next turn shows.
    expect(tabActivityOf(play([START, END, ASK]))).toBe('waiting');
  });

  it('counts Claude waiting in the terminal as waiting for the person', () => {
    const attention = event({ kind: 'attention', reason: 'question', message: '', skipped: false });
    expect(tabActivityOf(play([START, attention]))).toBe('waiting');
  });

  it('no longer waits once the card is answered, and a new turn clears the unseen end', () => {
    const answered = play([START, ASK, { type: 'permission_cancel', id: '1', reason: 'terminal' }]);
    expect(tabActivityOf(answered)).toBe('working');
    expect(tabActivityOf(play([START, END, START]))).toBe('working');
  });
});

describe('useTabActivity and markSeen', () => {
  let tabIds: string[] = [];

  function openTab(): string {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
    tabIds.push(tabId);
    useChatStore.getState().begin(tabId);
    useChatStore.getState().activate(tabId, '2.1.325', null, null);
    return tabId;
  }

  afterEach(() => {
    for (const tabId of tabIds) {
      useChatStore.getState().remove(tabId);
      useTerminalStore.getState().closeTab(tabId);
    }
    tabIds = [];
  });

  it('shows the unseen end on a tab that is not selected, until it is seen', () => {
    const background = openTab();
    const selected = openTab();
    useTerminalStore.getState().activateTab(1, selected);
    for (const tabId of [background, selected]) {
      useChatStore.getState().receive(tabId, START);
      useChatStore.getState().receive(tabId, END);
    }
    const marks = renderHook(() => [useTabActivity(background), useTabActivity(selected)]);
    expect(marks.result.current).toEqual(['unseen', null]);
    expect(useChatStore.getState().chats[selected]?.hasUnseenEnd).toBe(true);
    act(() => markSeen(background));
    expect(marks.result.current).toEqual([null, null]);
    expect(useChatStore.getState().chats[background]?.hasUnseenEnd).toBe(false);
  });

  it('shows work and waiting on the selected tab too', () => {
    const tabId = openTab();
    useTerminalStore.getState().activateTab(1, tabId);
    const mark = renderHook(() => useTabActivity(tabId));
    act(() => useChatStore.getState().receive(tabId, START));
    expect(mark.result.current).toBe('working');
    act(() => useChatStore.getState().receive(tabId, ASK));
    expect(mark.result.current).toBe('waiting');
  });
});
