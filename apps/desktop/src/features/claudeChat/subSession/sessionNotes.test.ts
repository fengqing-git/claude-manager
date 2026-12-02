import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { INITIAL_CHAT } from '../chatModel';
import { ask, send } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { forgetGroup, groupOf, joinGroup, noteMember, notesFor } from './sessionNotes';
import { useSubSessionStore } from './subSessionStore';

// Not the original's other exports: importing it would bring this module in first, unmocked.
vi.mock('../chatRoute', () => ({ send: vi.fn(), ask: vi.fn(async () => null) }));

const PATH = '/home/luke/.local/share/claude-manager/session-notes/root-session';

function chatTab(session: string | null): string {
  const id = useTerminalStore.getState().openTab(1, 'claude', '/work/app', { chat: true });
  useChatStore.setState((state) => ({
    chats: { ...state.chats, [id]: { ...INITIAL_CHAT, phase: 'active', sessionId: session } },
  }));
  return id;
}

afterEach(() => {
  for (const id of Object.keys(useTerminalStore.getState().tabs)) forgetGroup(id);
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {} });
  useSubSessionStore.setState({ links: {}, titles: {}, records: {} });
});

describe('the group a conversation is in', () => {
  it('is named after the conversation at the top, however deep it goes', () => {
    useSubSessionStore.setState({
      links: {
        'grandchild-session': { parent: 'child-session', title: 'b', at: 2 },
        'child-session': { parent: 'root-session', title: 'a', at: 1 },
      },
    });
    expect(groupOf(chatTab('grandchild-session'))).toBe('root-session');
    expect(groupOf(chatTab('root-session'))).toBe('root-session');
    expect(groupOf(chatTab(null))).toBeNull();
  });

  it('never goes round a loop of links', () => {
    useSubSessionStore.setState({
      links: {
        a: { parent: 'b', title: '', at: 1 },
        b: { parent: 'a', title: '', at: 1 },
      },
    });
    expect(['a', 'b']).toContain(groupOf(chatTab('a')));
  });

  it('is the one a sub-session started here joined, before its own session is known', () => {
    const child = chatTab(null);
    joinGroup(child, 'root-session');
    expect(groupOf(child)).toBe('root-session');
  });
});

describe('the notes folder', () => {
  it('is asked of the tab’s conversation by its group', async () => {
    vi.mocked(ask).mockResolvedValueOnce({
      type: 'notes_folder',
      requestId: 'n-1',
      path: PATH,
    });
    const tab = chatTab('root-session');
    expect(await notesFor(tab)).toEqual({ group: 'root-session', path: PATH });
    expect(ask).toHaveBeenCalledWith(
      tab,
      { type: 'notes_folder', group: 'root-session' },
      expect.any(Number),
    );
  });

  it('is none when the bridge could not make it, or the tab has no session yet', async () => {
    vi.mocked(ask).mockResolvedValueOnce({ type: 'notes_failed', requestId: 'n-2' });
    expect(await notesFor(chatTab('root-session'))).toBeNull();
    expect(await notesFor(chatTab(null))).toBeNull();
  });

  it('stays while any session of the group exists: each one is named to the bridge', () => {
    const child = chatTab(null);
    joinGroup(child, 'root-session');
    noteMember(child, 'child-session');
    expect(send).toHaveBeenCalledWith(child, {
      type: 'notes_member',
      group: 'root-session',
      session: 'child-session',
    });
    vi.mocked(send).mockClear();
    noteMember(child, '../escape');
    noteMember(chatTab(null), 'other-session');
    expect(send).not.toHaveBeenCalled();
  });
});
