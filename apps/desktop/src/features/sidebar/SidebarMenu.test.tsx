import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useSubSessionStore } from '@/features/claudeChat/subSession/subSessionStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { personalConversation } from '@/ipc/mock/conversationIndex';
import { codexBeside, ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

/** The first look at the whole area loads a lot. */
const SLOW = { timeout: 10_000 };

const connect = () => createMockConnection({ live: false, latency: 0, sampleConversations: true });

function render(connection = connect(), view = sampleInstance('work')) {
  const rendered = renderWithProviders(<TerminalArea view={view} />, { connection });
  const menuOn = async (row: HTMLElement | undefined) => {
    row?.focus();
    await rendered.user.keyboard('{Shift>}{F10}{/Shift}');
    return within(await screen.findByRole('menu'));
  };
  return { ...rendered, menuOn };
}

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useSubSessionStore.setState({ links: {} });
  useTerminalStore.getState().closeAll();
  vi.restoreAllMocks();
});

describe('a row’s menu', () => {
  it('says why a conversation that has not started has no name or pin of its own yet', async () => {
    useTerminalStore.getState().openTab(1, 'claude', '/Users/me/Developer/app', { chat: true });
    const { menuOn, unmount } = render();
    const tree = await screen.findByRole('treegrid', { name: '對話列表' }, SLOW);
    const menu = await menuOn(await within(tree).findByRole('row', { name: /^新對話/ }));
    for (const name of [/^重新命名/, /^置頂/]) {
      const item = menu.getByRole('menuitem', { name });
      expect(item).toHaveAttribute('aria-disabled', 'true');
      expect(item).toHaveTextContent('對話開好後才能使用');
    }
    unmount();
  });

  it('goes by where the list shows a folder, while its move is still being saved', async () => {
    const connection = connect();
    const { call } = connection.client;
    vi.spyOn(connection.client, 'call').mockImplementation(((method: string, params: never) =>
      method === 'conversations.arrangeProjects'
        ? new Promise(() => {})
        : call.call(connection.client, method as never, params)) as typeof call);
    const { user, menuOn, unmount } = render(connection);
    await screen.findByRole('row', { name: /^legacy-api，/ }, SLOW);
    const folders = () => [...document.querySelectorAll<HTMLElement>('[role=row][data-project]')];
    const name = folders().at(-1)?.dataset.project;
    folders().at(-1)?.focus();
    await user.keyboard('{Alt>}{ArrowUp}{/Alt}');
    const moved = folders().at(-2);
    expect(moved?.dataset.project).toBe(name);
    const menu = await menuOn(moved);
    expect(menu.getByRole('menuitem', { name: /^下移/ })).not.toHaveAttribute('aria-disabled');
    unmount();
  });
});

describe('the menu of a conversation that goes on in a terminal', () => {
  const APP = '/Users/me/Developer/app';
  const SESSION = personalConversation(10);
  const OTHER = { session: personalConversation(11), title: 'fish 的補全設定' };
  const provider = 'codex';
  const terminal = () => useTerminalStore.getState();
  const order = () => terminal().order[2] ?? [];
  const CLOSE = { name: /^關閉分頁/ };
  const CLOSE_TERMINAL = { name: '關閉終端機' };
  const CLOSE_OTHERS = { name: '關閉其他分頁' };
  const RESUME = { name: '接續對話' };

  function openChat() {
    const id = terminal().openTab(2, 'claude', APP, { chat: true, provider, resume: SESSION });
    terminal().updateTab(id, { phase: 'ready' });
    return id;
  }

  function openTerminal(session = SESSION) {
    const continues = { provider, session, folder: APP } as const;
    const id = terminal().openTab(2, 'shell', APP, { continues });
    terminal().updateTab(id, { phase: 'ready' });
    return id;
  }

  async function show() {
    const connection = connect();
    connection.scenarios.codex.play(2, 'signedIn');
    const rendered = render(connection, codexBeside(sampleInstance('personal')));
    const row = () => screen.findByRole('row', { name: /^登入逾時的錯誤訊息/ }, SLOW);
    await row();
    return { ...rendered, menuOfIt: async () => rendered.menuOn(await row()) };
  }

  it('closes the terminal alone, and goes back to the chat', async () => {
    const chat = openChat();
    openTerminal();
    const { user, menuOfIt, unmount } = await show();
    const menu = await menuOfIt();
    // Its terminal is on screen, and the keys close the whole conversation from there too.
    expect(menu.getByRole('menuitem', CLOSE)).toHaveTextContent('⌘W');
    await user.click(menu.getByRole('menuitem', CLOSE_TERMINAL));
    expect(order()).toEqual([chat]);
    expect(terminal().active[2]).toBe(chat);
    unmount();
  });

  it('goes by the terminal where that is all there is: it runs, and closes', async () => {
    openTerminal();
    const { user, menuOfIt, unmount } = await show();
    const menu = await menuOfIt();
    expect(menu.queryByRole('menuitem', RESUME)).toBeNull();
    expect(menu.queryByRole('menuitem', CLOSE_TERMINAL)).toBeNull();
    await user.click(menu.getByRole('menuitem', CLOSE));
    await waitFor(() => expect(order()).toEqual([]));
    unmount();
  });

  it('takes it up again in its chat once such a terminal ended', async () => {
    terminal().updateTab(openTerminal(), { phase: 'exited' });
    const { user, menuOfIt, unmount } = await show();
    const menu = await menuOfIt();
    expect(menu.getByRole('menuitem', CLOSE)).toBeInTheDocument();
    await user.click(menu.getByRole('menuitem', RESUME));
    const chats = () => Object.values(terminal().tabs).filter((tab) => tab.chat);
    await waitFor(() => expect(chats()).toMatchObject([{ provider, resume: SESSION }]));
    unmount();
  });

  it('counts its two sides as one: with nothing else open there is no other to close', async () => {
    openChat();
    openTerminal();
    const { menuOfIt, unmount } = await show();
    const menu = await menuOfIt();
    expect(menu.getByRole('menuitem', CLOSE_OTHERS)).toHaveAttribute('aria-disabled', 'true');
    unmount();
  });

  it('closes with a sub-session of which only the terminal is left', async () => {
    openChat();
    openTerminal(OTHER.session);
    const { connection, user, menuOfIt, unmount } = await show();
    const link = { instance: ids.personal, parent: SESSION, ...OTHER };
    await act(() => connection.client.call('conversations.link', link));
    const level = (name: RegExp) =>
      Number(screen.getByRole('row', { name }).getAttribute('aria-level'));
    await waitFor(() => expect(level(/^fish 的補全設定/)).toBe(level(/^登入逾時的錯誤訊息/) + 1));
    const menu = await menuOfIt();
    await user.click(menu.getByRole('menuitem', { name: '連同子對話一起關閉' }));
    await waitFor(() => expect(order()).toEqual([]));
    unmount();
  });
});
