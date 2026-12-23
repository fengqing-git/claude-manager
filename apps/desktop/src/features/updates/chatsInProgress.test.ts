import { afterEach, describe, expect, it } from 'vitest';
import { patchChat } from '@/features/claudeChat/chatTestKit';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { hasQueuedMessages, readChatsInProgress } from './chatsInProgress';
import { asking, END, forgetChats, openChat, START } from './updateTestKit';

afterEach(() => forgetChats());

describe('the chats an update would interrupt', () => {
  it('lists those at work first, then those waiting, by account and tab', () => {
    const personalWorking = openChat(2, '整理文件', START);
    const workAsking = openChat(1, '修正登入', START, asking('p1'));
    const workWorking = openChat(1, '跑測試', START);
    openChat(1, '已經結束', START, END);
    expect(readChatsInProgress()).toEqual([
      { tabId: workWorking, slot: 1, work: 'working' },
      { tabId: personalWorking, slot: 2, work: 'working' },
      { tabId: workAsking, slot: 1, work: 'waiting' },
    ]);
  });

  it('leaves out tabs that are not up, ended while the app was away, or only a terminal', () => {
    const starting = openChat(1, '還在開', START);
    useTerminalStore.getState().updateTab(starting, { phase: 'starting' });
    const ended = openChat(1, '中斷了', START);
    useTerminalStore
      .getState()
      .updateTab(ended, { held: { kind: 'ended', reason: 'daemon_restarted' } });
    const terminal = useTerminalStore.getState();
    const plain = terminal.openTab(1, 'claude', '/Users/me/Developer/app');
    terminal.updateTab(plain, { phase: 'ready' });
    const attaching = openChat(1, '接回中', START);
    useTerminalStore.getState().updateTab(attaching, { held: { kind: 'attaching' } });
    expect(readChatsInProgress()).toEqual([{ tabId: attaching, slot: 1, work: 'working' }]);
  });

  it('knows a tab with messages waiting to go after its turn', () => {
    const tabId = openChat(1, '排隊', START);
    expect(hasQueuedMessages(tabId)).toBe(false);
    const next = { id: 'w1', text: '然後提交', images: [], state: 'waiting' } as const;
    patchChat(tabId, { waiting: [next] });
    expect(hasQueuedMessages(tabId)).toBe(true);
    // Not sent, or kept for a used-up limit: what is behind it goes nowhere either.
    const held = { ...next, id: 'w0', state: 'failed' } as const;
    patchChat(tabId, { waiting: [held] });
    expect(hasQueuedMessages(tabId)).toBe(false);
    patchChat(tabId, { waiting: [held, next] });
    expect(hasQueuedMessages(tabId)).toBe(false);
  });
});
