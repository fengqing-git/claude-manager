import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { engineOption } from './engineControl';

const terminal = () => useTerminalStore.getState();

afterEach(() => {
  for (const id of Object.keys(terminal().tabs)) {
    useChatStore.getState().remove(id);
    terminal().closeTab(id);
  }
});

describe('the engine a conversation started from another takes along', () => {
  it('is what that one chose for itself', () => {
    const tab = terminal().openTab(1, 'claude', '/work', { chat: true });
    showChat(tab, { engine: { choice: 'desktop', inUse: 'desktop', isSwitching: false } });
    expect(engineOption(tab)).toEqual({ engine: 'desktop' });
  });

  it('is the account’s where it chose none, whatever it was started with', () => {
    const tab = terminal().openTab(1, 'claude', '/work', { chat: true, engine: 'cli' });
    showChat(tab, { engine: { choice: null, inUse: 'desktop', isSwitching: false } });
    expect(engineOption(tab)).toEqual({});
  });

  it('is what its tab was opened with until its claude runs', () => {
    const tab = terminal().openTab(1, 'claude', '/work', { chat: true, engine: 'cli' });
    expect(engineOption(tab)).toEqual({ engine: 'cli' });
    expect(engineOption('gone')).toEqual({});
  });
});
