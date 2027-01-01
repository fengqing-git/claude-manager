// A conversation whose agent has no terminal view of its own, gone on with in a terminal beside its
// chat: one row all the same, on screen as either, whose mark says what presses most of the two and
// whose × closes both. With its chat on another conversation, the row is the terminal's.
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ChatState } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { useSubSessionStore } from '@/features/claudeChat/subSession/subSessionStore';
import { goOnInTerminal } from '@/features/terminal/besideChat';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { type TabPhase, useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { personalConversation } from '@/ipc/mock/conversationIndex';
import type { ConversationIndex, IndexedConversation } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { currentProjectKey } from './currentProject';
import { terminalTab } from './projectBulk/bulkTestKit';
import { useSidebarStore } from './sidebarStore';
import { buildSidebarTree } from './sidebarTree';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));
vi.mock('@/features/terminal/terminalFocus', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalFocus')>()),
  requestTerminalFocus: vi.fn(),
}));

const SLOT = 2;
const APP = '/Users/me/Developer/app';
const NOTES = '/Users/me/Documents/notes';
/** One with Codex, and one with Claude in another folder. */
const LOGIN = personalConversation(10);
const MEETING = personalConversation(1);
const NEXT = '0192f7a0-0006-7000-8002-0000000000e1';
const CLOSE = '關閉分頁';

const store = () => useTerminalStore.getState();
const onScreen = () => store().active[SLOT] ?? '';
const openIds = () => store().order[SLOT] ?? [];

/** The chat with Codex, up and idle. */
function openChat(): string {
  const id = store().openTab(SLOT, 'claude', APP, { chat: true, provider: 'codex', resume: LOGIN });
  store().updateTab(id, { phase: 'ready' });
  showChat(id, {
    sessionId: LOGIN,
    items: [{ kind: 'user', id: 'said', text: 'hello', images: [] }],
  });
  return id;
}

function openOther(): string {
  const id = store().openTab(SLOT, 'claude', NOTES, { chat: true, resume: MEETING });
  store().updateTab(id, { phase: 'ready' });
  return id;
}

/** Goes on with the chat in a terminal, which comes on screen. */
function goOn(chat: string, phase: TabPhase = 'ready'): string {
  act(() => goOnInTerminal(chat));
  const terminal = onScreen();
  act(() => store().updateTab(terminal, { phase }));
  return terminal;
}

async function show(
  connection = createMockConnection({ live: false, latency: 0, sampleConversations: true }),
) {
  connection.scenarios.codex.play(SLOT, 'signedIn');
  const sample = sampleInstance('personal');
  const view = { ...sample, instance: { ...sample.instance, hasCodex: true } };
  const rendered = renderWithProviders(<TerminalArea view={view} />, { connection });
  const tree = await screen.findByRole('treegrid', { name: '對話列表' });
  await within(tree).findByText('整理這週的會議記錄');
  const find = (session: string) => tree.querySelector<HTMLElement>(`[data-key="${session}"]`);
  const row = () => find(LOGIN) as HTMLElement;
  return { ...rendered, tree, find, row };
}

/** What a row says after its title and its agent. */
const said = (row: HTMLElement) => row.getAttribute('aria-label')?.split('，').slice(2);

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useSubSessionStore.setState({ links: {} });
  useChatStore.setState({ chats: {} });
  store().closeAll();
  vi.mocked(requestTerminalFocus).mockClear();
  vi.restoreAllMocks();
});

describe('a conversation that goes on in a terminal beside its chat', () => {
  it('stays one row, with nothing under it, and is the one on screen', async () => {
    const chat = openChat();
    const { tree, row, unmount } = await show();
    goOn(chat);
    expect(openIds()).toHaveLength(2);
    expect(within(tree).queryByRole('row', { name: /^終端機/ })).toBeNull();
    expect(row().querySelector('.chevron')).toBeNull();
    expect(row()).toHaveAttribute('aria-selected', 'true');
    expect(row()).toHaveAttribute('data-current', 'true');
    unmount();
  });

  it.each<[string, Partial<ChatState>, TabPhase, string[]]>([
    ['that its terminal starts', {}, 'connecting', ['執行中', '正在啟動']],
    ['that its terminal could not open', {}, 'failed', ['執行中', '終端機無法開啟']],
    [
      'that it works, whose terminal could not open',
      { isRunning: true },
      'failed',
      ['執行中', '進行中'],
    ],
    [
      'that it is done, whose terminal could not open',
      { hasUnseenEnd: true },
      'failed',
      ['執行中', '已完成', '還沒看'],
    ],
    [
      'that it works, rather than that its terminal starts',
      { isRunning: true },
      'starting',
      ['執行中', '進行中'],
    ],
    [
      'that it waits for the person, before all else',
      { attention: { reason: 'question', message: '' } },
      'failed',
      ['執行中', '等你回答'],
    ],
    ['only that it runs, once its terminal is over', {}, 'exited', ['執行中']],
  ])('says %s, with another conversation on screen', async (_, patch, phase, words) => {
    const other = openOther();
    const chat = openChat();
    const { row, unmount } = await show();
    goOn(chat, phase);
    act(() => {
      patchChat(chat, patch);
      store().activateTab(SLOT, other);
    });
    expect(row()).not.toHaveAttribute('data-current');
    expect(said(row())).toEqual(words);
    unmount();
  });

  it('says which of the two could not open, to the pointer as well', async () => {
    const chat = openChat();
    const { row, unmount } = await show();
    const terminal = goOn(chat);
    const fail = (id: string) =>
      act(() =>
        store().updateTab(id, { phase: 'failed', error: apiError('codex_server_failed', 'no') }),
      );
    const tooltip = () => row().querySelector('[data-row-title]')?.getAttribute('title');
    fail(terminal);
    expect(row().querySelector('.failed')).not.toBeNull();
    expect(said(row())).toContain('終端機無法開啟');
    expect(tooltip()).toContain('終端機無法開啟');
    fail(chat);
    expect(said(row())).toContain('無法開啟');
    act(() => store().updateTab(terminal, { phase: 'ready', error: null }));
    expect(said(row())).toContain('無法開啟');
    expect(tooltip()).not.toContain('終端機');
    unmount();
  });

  it('has no news for a person who looks at its terminal', async () => {
    const other = openOther();
    const chat = openChat();
    const { row, unmount } = await show();
    goOn(chat);
    act(() => patchChat(chat, { hasUnseenEnd: true }));
    expect(said(row())).toEqual(['執行中']);
    act(() => store().activateTab(SLOT, other));
    expect(said(row())).toEqual(['執行中', '已完成', '還沒看']);
    unmount();
  });

  it('closes both at one press of its ×', async () => {
    const other = openOther();
    const chat = openChat();
    const { user, row, unmount } = await show();
    goOn(chat);
    expect(openIds()).toHaveLength(3);
    await user.click(within(row()).getByTitle(CLOSE));
    await waitFor(() => expect(openIds()).toEqual([other]));
    unmount();
  });

  it('comes back as the side the person left by Return in the search, with the keyboard', async () => {
    const other = openOther();
    const chat = openChat();
    const { user, unmount } = await show();
    const terminal = goOn(chat);
    act(() => store().activateTab(SLOT, other));
    vi.mocked(requestTerminalFocus).mockClear();
    await user.type(screen.getByRole('searchbox', { name: '搜尋對話' }), '登入逾時{Enter}');
    expect(onScreen()).toBe(terminal);
    expect(requestTerminalFocus).toHaveBeenLastCalledWith(terminal);
    unmount();
  });

  it('leaves the folder that the person folded as it is', async () => {
    const chat = openChat();
    const { tree, unmount } = await show();
    const folder = within(tree).getByRole('row', { name: /^app，/ });
    expect(folder).toHaveAttribute('aria-expanded', 'true');
    act(() => useSidebarStore.setState({ projects: { [ids.personal]: { [APP]: false } } }));
    goOn(chat);
    expect(folder).toHaveAttribute('aria-expanded', 'false');
    expect(folder).toHaveAttribute('data-holds-current', 'true');
    unmount();
  });

  it('counts as one where it is folded away', async () => {
    const chat = openChat();
    const { connection, find, unmount } = await show();
    goOn(chat);
    act(() => useSidebarStore.setState({ folded: { [ids.personal]: { [MEETING]: true } } }));
    const link = { instance: ids.personal, session: LOGIN, parent: MEETING, title: 'login' };
    await act(() => connection.client.call('conversations.link', link));
    await waitFor(() => expect(find(LOGIN)).toBeNull());
    expect(find(MEETING)).toHaveAccessibleName(/，1 個子對話$/);
    unmount();
  });
});

describe('one whose terminal alone is left', () => {
  /** Its chat went on to a new conversation, which is on screen. */
  async function leave() {
    const chat = openChat();
    const shown = await show();
    const terminal = goOn(chat);
    act(() => {
      store().activateTab(SLOT, chat);
      patchChat(chat, { sessionId: NEXT, items: [] });
    });
    return { ...shown, chat, terminal };
  }

  it('still runs, and a press on it goes to the terminal', async () => {
    const { user, find, row, terminal, unmount } = await leave();
    expect(find(NEXT)).toHaveAttribute('data-current', 'true');
    expect(row()).not.toHaveAttribute('data-current');
    expect(row()).toHaveAttribute('data-tab', terminal);
    expect(said(row())).toEqual(['執行中']);
    await user.click(row());
    expect(onScreen()).toBe(terminal);
    expect(row()).toHaveAttribute('data-current', 'true');
    unmount();
  });

  it('says that something new came in it, not that a turn ended', async () => {
    const { row, unmount } = await leave();
    act(() => useSidebarStore.setState({ seen: { [ids.personal]: { since: 0, at: {} } } }));
    expect(said(row())).toEqual(['執行中', '有新內容']);
    unmount();
  });

  it.each([
    ['its ×', (row: HTMLElement) => fireEvent.click(within(row).getByTitle(CLOSE))],
    [
      'the middle button',
      (row: HTMLElement) =>
        fireEvent(row, new MouseEvent('auxclick', { bubbles: true, button: 1 })),
    ],
  ])('closes the terminal by %s', async (_, close) => {
    const { row, chat, unmount } = await leave();
    close(row());
    await waitFor(() => expect(openIds()).toEqual([chat]));
    expect(within(row()).queryByTitle(CLOSE)).toBeNull();
    unmount();
  });

  it('is said to run by the question before it is deleted', async () => {
    const { user, row, unmount } = await leave();
    act(() => row().focus());
    await user.keyboard('{Shift>}{F10}{/Shift}');
    await user.click(await screen.findByRole('menuitem', { name: '刪除對話…' }));
    expect(await screen.findByText(/會先結束再刪除/)).toBeVisible();
    unmount();
  });

  it('stays in sight past a folder’s first page while the terminal runs', async () => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const call = connection.client.call.bind(connection.client);
    const now = new Date().toISOString();
    vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
      const answer = await call(method, params as never);
      if (method !== 'conversations.index') return answer as never;
      const index = answer as ConversationIndex;
      const known = index.conversations.find(({ session }) => session === LOGIN);
      const newer = Array.from({ length: 12 }, (_, at) => ({
        ...known,
        session: `00000000-0000-4000-8000-${String(at).padStart(12, '0')}`,
        updatedAt: now,
      }));
      return { ...index, conversations: [...index.conversations, ...newer] } as never;
    });
    const terminal = store().openTab(SLOT, 'shell', APP, {
      continues: { provider: 'codex', session: LOGIN, folder: APP },
    });
    store().updateTab(terminal, { phase: 'ready' });
    openOther();
    const { find, unmount } = await show(connection);
    expect(find(LOGIN)).not.toBeNull();
    act(() => store().updateTab(terminal, { phase: 'exited', exitCode: 0 }));
    expect(find(LOGIN)).toBeNull();
    unmount();
  });

  it('is in the project of its row, however the terminal spells the folder', () => {
    const real = '/Volumes/Work/app';
    const tree = buildSidebarTree({
      tabs: [{ tab: terminalTab('terminal', LOGIN), session: null }],
      conversations: [{ session: LOGIN, project: real, cwd: real } as IndexedConversation],
      projects: [],
      links: new Map(),
      pins: new Map(),
    });
    expect(currentProjectKey({ kind: 'project', path: APP }, tree, LOGIN, null)).toBe(real);
  });
});

describe('a shell beside it', () => {
  it('has its own row, and its × closes nothing else', async () => {
    const chat = openChat();
    const { user, tree, row, unmount } = await show();
    const terminal = goOn(chat);
    let shell = '';
    act(() => {
      shell = store().openTab(SLOT, 'shell', APP);
    });
    const own = within(tree).getByRole('row', { name: /^Shell，/ });
    expect(own).toHaveAttribute('data-tab', shell);
    expect(own).toHaveAttribute('aria-level', row().getAttribute('aria-level'));
    expect(row()).not.toHaveAttribute('data-current');
    await user.click(within(own).getByTitle(CLOSE));
    await waitFor(() => expect(openIds()).toEqual([chat, terminal]));
    unmount();
  });
});
