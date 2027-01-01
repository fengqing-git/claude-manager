import { afterEach, describe, expect, it } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { currentTabRecord } from './tabRecord';
import { useTerminalStore } from './terminalStore';

const APP = '/Users/me/app';
const SESSION = '0f8fad5b-d9cb-469f-a165-70867728950e';
const store = () => useTerminalStore.getState();

afterEach(() => {
  store().closeAll();
  useChatStore.setState({ chats: {} });
});

describe('the tab the app comes back to', () => {
  it('is the chat while its terminal is on screen, which ends with the app', () => {
    const other = store().openTab(1, 'claude', APP, { chat: true });
    const chat = store().openTab(1, 'claude', APP, { chat: true, provider: 'codex' });
    showChat(chat, { sessionId: SESSION });
    const terminal = store().openTab(1, 'shell', APP, {
      continues: { provider: 'codex', session: SESSION, folder: APP },
    });
    const isActive = () => [other, chat].map((id) => currentTabRecord(id)?.isActive === true);
    expect(isActive()).toEqual([false, true]);
    store().openTab(1, 'shell', APP);
    expect(isActive()).toEqual([false, false]);
    store().activateTab(1, other);
    expect(isActive()).toEqual([true, false]);
    // The chat went on to another conversation, and the terminal is not its other side any more.
    store().activateTab(1, terminal);
    patchChat(chat, { sessionId: 'another' });
    expect(isActive()).toEqual([false, false]);
  });
});
