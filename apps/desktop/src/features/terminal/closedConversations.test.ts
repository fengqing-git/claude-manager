import { afterEach, describe, expect, it, vi } from 'vitest';
import { type ChatState, INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { apiError } from '@/ipc/errors';
import type { ErrorCode } from '@/ipc/types';
import { forgetAllClosed, forgetClosed, useClosedConversations } from './closedConversations';
import { closeAccountTabs, closeTab, closeTabByPerson, closeTabs } from './tabActions';
import { useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({ disposeTerminal: vi.fn() }));

const APP = '/work/app';
const store = () => useTerminalStore.getState();
const open = (resume?: string, options: { fork?: boolean; slot?: number } = {}) =>
  store().openTab(options.slot ?? 1, 'claude', APP, {
    chat: true,
    ...(resume ? { resume } : {}),
    ...(options.fork ? { fork: true } : {}),
  });

/** The terminal in which the conversation goes on, in a worktree of the project. */
const openTerminal = (session: string) =>
  store().openTab(1, 'shell', APP, {
    continues: { provider: 'codex', session, folder: `${APP}/tree` },
  });

/** What the tab's `claude` is on, and what the person said there. */
function talk(tab: string, sessionId: string, said: readonly string[]): void {
  const chat: ChatState = {
    ...INITIAL_CHAT,
    sessionId,
    items: said.map((id) => ({ kind: 'user' as const, id, text: 'hi', images: [] })),
  };
  useChatStore.setState((state) => ({ chats: { ...state.chats, [tab]: chat } }));
}

const closed = (slot = 1) =>
  (useClosedConversations.getState()[slot] ?? []).map(({ session }) => session);

afterEach(() => {
  vi.useRealTimers();
  store().closeAll();
  forgetAllClosed();
  useChatStore.setState({ chats: {} });
});

describe('what counts as closed', () => {
  it('is a conversation the person closed, not one the app put another tab in place of', () => {
    closeTabByPerson(open('a'));
    closeTab(open('b'));
    expect(closed()).toEqual(['a']);
    expect(useClosedConversations.getState()[1]).toEqual([{ session: 'a', cwd: APP }]);
  });

  it('leaves out shells, and conversations nothing was said in', () => {
    const shell = store().openTab(1, 'shell', APP);
    const empty = open();
    talk(empty, 'empty', []);
    const copy = open('original', { fork: true });
    talk(copy, 'copy', ['history-1']);
    // Taken up, then cleared: it is on another one, still empty.
    const cleared = open('before');
    talk(cleared, 'after', []);
    closeTabs([shell, empty, copy, cleared]);
    expect(closed()).toEqual([]);

    const said = open();
    talk(said, 'said', ['user-1']);
    const forked = open('original', { fork: true });
    talk(forked, 'forked', ['history-1', 'user-2']);
    closeTabs([said, forked]);
    expect(closed().sort()).toEqual(['forked', 'said']);
  });

  it('keeps those closed together in the order they were looked at, the last one on top', () => {
    vi.useFakeTimers();
    const [a, b, c] = [open('a'), open('b'), open('c')];
    for (const id of [a, c, b]) {
      store().activateTab(1, id);
      vi.advanceTimersByTime(1000);
    }
    closeTabs([a, b, c]);
    expect(closed()).toEqual(['a', 'c', 'b']);
  });

  it('is one that was left in its terminal alone too, in its project and as its agent’s', () => {
    closeTabByPerson(openTerminal('a'));
    const one = { session: 'a', cwd: APP, provider: 'codex' };
    expect(useClosedConversations.getState()[1]).toEqual([one]);
  });

  it('counts the chat and the terminal of one once, by the side looked at last', () => {
    vi.useFakeTimers();
    const [chat, beside, other] = [open('a'), openTerminal('a'), open('b')];
    for (const id of [chat, other, beside]) {
      store().activateTab(1, id);
      vi.advanceTimersByTime(1000);
    }
    closeTabs([chat, beside, other]);
    expect(closed()).toEqual(['b', 'a']);
  });

  it('goes by what became of its chat, not of the terminal beside it', () => {
    const away = { phase: 'failed', error: apiError('folder_missing', 'no') } as const;
    closeTabByPerson(open('a'));
    const [chat, beside] = [open('b'), openTerminal('b')];
    store().updateTab(beside, away);
    closeTabs([chat, beside]);
    expect(closed()).toEqual(['a', 'b']);
    const [gone, running] = [open('c'), openTerminal('c')];
    store().updateTab(gone, away);
    closeTabs([gone, running]);
    expect(closed()).toEqual(['c', 'a', 'b']);
  });

  it('has a conversation once, where it was closed last', () => {
    closeTabByPerson(open('a'));
    closeTabByPerson(open('b'));
    closeTabByPerson(open('a'));
    expect(closed()).toEqual(['b', 'a']);
  });

  it('comes back after the others when its folder could not be reached', () => {
    const fail = (session: string, code: ErrorCode) => {
      const id = open(session);
      store().updateTab(id, { phase: 'failed', error: apiError(code, 'no') });
      closeTabByPerson(id);
    };
    closeTabByPerson(open('a'));
    closeTabByPerson(open('b'));
    fail('deleted', 'folder_missing');
    expect(closed()).toEqual(['deleted', 'a', 'b']);
    fail('unshared', 'folder_not_shared');
    expect(closed()).toEqual(['unshared', 'deleted', 'a', 'b']);
    // What else failed may work the next time.
    fail('late', 'proxy_timeout');
    expect(closed()).toEqual(['unshared', 'deleted', 'a', 'b', 'late']);
  });

  it('is of each account alone, and goes with the conversation or the account', () => {
    closeTabByPerson(open('a'));
    closeTabByPerson(open('b'));
    closeTabByPerson(open('other', { slot: 2 }));
    expect([closed(1), closed(2)]).toEqual([['a', 'b'], ['other']]);
    forgetClosed('b');
    closeAccountTabs(2);
    expect([closed(1), closed(2)]).toEqual([['a'], []]);
  });

  it('goes back fifty at most', () => {
    for (let n = 1; n <= 52; n += 1) closeTabByPerson(open(`s${n}`));
    expect(closed()).toHaveLength(50);
    expect(closed().at(0)).toBe('s3');
    expect(closed().at(-1)).toBe('s52');
  });
});
