// ⇧⌘T, the ＋ menu's item and the menu bar's: the conversations the person closed come back one at
// a time, the last one first, as pressing their rows in the list would bring them back.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SHORTCUTS, triggerShortcut } from '@/app/shortcuts';
import { unplugged } from '@/features/accounts/disk/missingDiskTestKit';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { requestCloseTab, requestCloseTabs } from '@/features/claudeChat/worktree/worktreeClose';
import { useSidebarStore } from '@/features/sidebar/sidebarStore';
import { i18n } from '@/i18n';
import { createMockConnection } from '@/ipc/mock';
import { workConversation } from '@/ipc/mock/conversationIndex';
import { mockSessionId } from '@/ipc/mock/scripts/chatHistory';
import { queryKeys } from '@/ipc/queryKeys';
import type { ConversationIndex } from '@/ipc/types';
import { ids, pretendPlatform, sampleInstance } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { forgetAllClosed } from './closedConversations';
import { forgetDeletedSession } from './conversationActions';
import { TerminalArea } from './TerminalArea';
import { closeTab, closeTabByPerson } from './tabActions';
import { requestTerminalFocus } from './terminalFocus';
import { useTerminalStore } from './terminalStore';

vi.mock('./TabContent', () => ({ TabContent: () => <div data-testid="content" /> }));
vi.mock('./BackgroundSessions', () => ({ BackgroundSessions: () => null }));
vi.mock('./terminalFocus', async (original) => ({
  ...(await original<typeof import('./terminalFocus')>()),
  requestTerminalFocus: vi.fn(),
}));

const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const SPEED = workConversation(5);
const LOGIN = workConversation(4);
const POSTS = workConversation(10);
const RSS = workConversation(11);
/** Open in this computer's own Claude Code. */
const PAYMENT = mockSessionId(3);
/** Of the account that is stopped. */
const CHART = '0192f7a0-0006-7000-8004-000000000002';
/** The list has not read of it. */
const UNREAD = '0192f7a0-0006-7000-8001-0000000000e1';

const store = () => useTerminalStore.getState();
const onScreen = () => store().tabs[store().active[1] ?? '']?.resume ?? null;
const openNow = () => (store().order[1] ?? []).map((id) => store().tabs[id]?.resume ?? null);

function openTab(resume: string, cwd = APP): string {
  const id = store().openTab(1, 'claude', cwd, { chat: true, resume });
  store().updateTab(id, { phase: 'ready' });
  return id;
}

const press = (chord: string, target: EventTarget = window) =>
  act(async () => {
    target.dispatchEvent(
      new KeyboardEvent('keydown', { cancelable: true, bubbles: true, ...pressChord(chord) }),
    );
    await new Promise((resolve) => setTimeout(resolve, 30));
  });

async function show(account = sampleInstance('work'), row = /^首頁載入速度/) {
  pretendPlatform('mac');
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const told = vi.spyOn(connection.host, 'setCanReopen');
  const view = renderWithProviders(<TerminalArea view={account} />, { connection });
  const list = await screen.findByRole('treegrid', { name: '對話列表' });
  await within(list).findByRole('row', { name: row });
  return { ...view, list, told };
}

type Shown = Awaited<ReturnType<typeof show>>;

/** Done once the list was read again. */
async function deleteElsewhere({ connection, queryClient }: Shown, session: string) {
  const { work } = ids;
  await act(() =>
    connection.client.call('conversations.delete', { instance: work, session, stop: true }),
  );
  await waitFor(() => {
    const index = queryClient.getQueryData<ConversationIndex>(queryKeys.conversationIndex(work));
    expect(index?.conversations.map((listed) => listed.session)).not.toContain(session);
  });
}

/** Has the list say whether `folder` is shared with the account; done once it was read again. */
function sharingOf({ connection, queryClient }: Shown, folder: string) {
  const { client } = connection;
  const call = client.call.bind(client);
  let isShared = true;
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    const answer = await call(method, params as never);
    if (method !== 'conversations.index' || isShared) return answer;
    const index = answer as ConversationIndex;
    const projects = index.projects.map((project) =>
      project.path === folder ? { ...project, isLinuxOnly: true } : project,
    );
    return { ...index, projects } as never;
  });
  return async (next: boolean) => {
    isShared = next;
    const queryKey = queryKeys.conversationIndex(ids.work);
    await act(() => queryClient.invalidateQueries({ queryKey }));
  };
}

/** The ＋ menu's item. */
async function item(user: Shown['user']) {
  await user.click(await screen.findByRole('button', { name: '新增對話或 Shell' }));
  return screen.findByRole('menuitem', { name: /^重新開啟上次關閉的對話/ });
}

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  store().closeAll();
  forgetAllClosed();
  toastQueue.clear();
  vi.mocked(requestTerminalFocus).mockClear();
  vi.restoreAllMocks();
});

describe('⇧⌘T', () => {
  it('opens the conversation closed last again, then the one before it, then no more', async () => {
    const [speed, rss] = [openTab(SPEED), openTab(RSS, WEBSITE)];
    const { unmount } = await show();
    act(() => requestCloseTab(speed));
    act(() => requestCloseTab(rss));
    expect(openNow()).toEqual([]);
    await press('⇧⌘T');
    await waitFor(() => expect(openNow()).toEqual([RSS]));
    expect(store().tabs[store().active[1] ?? '']?.cwd).toBe(WEBSITE);
    expect(requestTerminalFocus).toHaveBeenLastCalledWith(store().active[1], expect.anything());
    await press('⇧⌘T');
    await waitFor(() => expect(onScreen()).toBe(SPEED));
    await press('⇧⌘T');
    expect(openNow().sort()).toEqual([SPEED, RSS].sort());
    unmount();
  });

  it('brings back one at a time what was closed together, the one on screen first', async () => {
    const ids = [openTab(SPEED), openTab(LOGIN), openTab(RSS, WEBSITE)];
    store().activateTab(1, ids[1] ?? '');
    const { unmount } = await show();
    act(() => requestCloseTabs(ids));
    expect(openNow()).toEqual([]);
    await press('⇧⌘T');
    await waitFor(() => expect(openNow()).toEqual([LOGIN]));
    // Pressed on, each comes on screen in turn and none is lost.
    await act(async () => {
      for (let time = 0; time < 2; time += 1) triggerShortcut(SHORTCUTS.reopenTab);
      await new Promise((resolve) => setTimeout(resolve, 60));
    });
    await waitFor(() => expect(openNow().sort()).toEqual([SPEED, LOGIN, RSS].sort()));
    unmount();
  });

  it('passes over one opened again since, and one deleted since', async () => {
    const ids = [openTab(SPEED), openTab(LOGIN), openTab(RSS, WEBSITE)] as const;
    const { user, list, unmount } = await show();
    for (const id of ids) act(() => requestCloseTab(id));
    await user.click(within(list).getByRole('row', { name: /^修正 RSS 的日期格式/ }));
    await waitFor(() => expect(openNow()).toEqual([RSS]));
    act(() => forgetDeletedSession(LOGIN));
    await press('⇧⌘T');
    await waitFor(() => expect(onScreen()).toBe(SPEED));
    expect(openNow()).toHaveLength(2);
    unmount();
  });

  it('passes over one that still goes on in its terminal', async () => {
    const [login, speed] = [openTab(LOGIN), openTab(SPEED)];
    const terminal = store().openTab(1, 'shell', APP, {
      continues: { provider: 'codex', session: SPEED, folder: APP },
    });
    store().updateTab(terminal, { phase: 'ready' });
    const { told, unmount } = await show();
    act(() => closeTabByPerson(login));
    act(() => closeTabByPerson(speed));
    await press('⇧⌘T');
    await waitFor(() => expect(onScreen()).toBe(LOGIN));
    expect(store().order[1]).toHaveLength(2);
    await waitFor(() => expect(told.mock.lastCall).toEqual([false]));
    unmount();
  });

  it('passes over one deleted on the phone, its tab closed before that or after', async () => {
    const [speed, login, rss] = [openTab(SPEED), openTab(LOGIN), openTab(RSS, WEBSITE)];
    const shown = await show();
    act(() => requestCloseTab(speed));
    act(() => requestCloseTab(login));
    await deleteElsewhere(shown, LOGIN);
    await deleteElsewhere(shown, RSS);
    act(() => requestCloseTab(rss));
    await press('⇧⌘T');
    await waitFor(() => expect(openNow()).toEqual([SPEED]));
    await waitFor(() => expect(shown.told.mock.lastCall).toEqual([false]));
    shown.unmount();
  });

  it('still offers one that a list cut short leaves out', async () => {
    const id = openTab(SPEED);
    const shown = await show();
    act(() => requestCloseTab(id));
    const { client } = shown.connection;
    const call = client.call.bind(client);
    vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
      const answer = await call(method, params as never);
      if (method !== 'conversations.index') return answer;
      return { ...(answer as object), isPartial: true } as never;
    });
    await deleteElsewhere(shown, SPEED);
    expect(shown.told.mock.lastCall).toEqual([true]);
    shown.unmount();
  });

  it('offers one that is open elsewhere again as long as it was left there', async () => {
    const [speed, payment] = [openTab(SPEED), openTab(PAYMENT)];
    const { user, told, unmount } = await show();
    act(() => requestCloseTab(speed));
    act(() => requestCloseTab(payment));
    const asked = () => screen.findByRole('alertdialog', { name: /正在這台 Mac/ });
    // Pressed on, the one before it opens, and nothing is asked over it.
    await act(async () => {
      for (let time = 0; time < 2; time += 1) triggerShortcut(SHORTCUTS.reopenTab);
      await new Promise((resolve) => setTimeout(resolve, 60));
    });
    await waitFor(() => expect(openNow()).toEqual([SPEED]));
    expect(screen.queryByRole('alertdialog')).toBeNull();

    await press('⇧⌘T');
    await user.click(within(await asked()).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(openNow()).toEqual([SPEED]);
    expect(told.mock.lastCall).toEqual([true]);

    await press('⇧⌘T');
    const takeOver = i18n.t('chat.history.inUse.takeOver');
    await user.click(within(await asked()).getByRole('button', { name: takeOver }));
    await waitFor(() => expect(onScreen()).toBe(PAYMENT));
    await waitFor(() => expect(told.mock.lastCall).toEqual([false]));
    unmount();
  });

  it('offers it again when the account could not start', async () => {
    const papers = '/Users/me/Research/papers';
    const id = store().openTab(4, 'claude', papers, { chat: true, resume: CHART });
    const { user, told, unmount } = await show(unplugged(), /^第三章的圖表重畫/);
    act(() => requestCloseTab(id));
    await press('⇧⌘T');
    const dialog = await screen.findByRole('alertdialog', { name: '無法啟動「Research」' });
    await user.click(within(dialog).getByRole('button', { name: '關閉' }));
    expect(store().order[4] ?? []).toEqual([]);
    expect(told.mock.lastCall).toEqual([true]);
    unmount();
  });

  it('says once that a folder is no longer shared, and goes on to those outside it', async () => {
    const tabs = [openTab(SPEED), openTab(POSTS, WEBSITE), openTab(RSS, WEBSITE)];
    const shown = await show();
    const { list, told, unmount } = shown;
    const setShared = sharingOf(shown, WEBSITE);
    for (const id of tabs) act(() => requestCloseTab(id));
    await setShared(false);
    await within(list).findByRole('row', { name: /^website，.*只在沙箱裡/ });
    await press('⇧⌘T');
    expect(await screen.findByText('這段對話只在帳號的沙箱裡')).toBeInTheDocument();
    expect(openNow()).toEqual([]);
    await press('⇧⌘T');
    await waitFor(() => expect(openNow()).toEqual([SPEED]));
    await waitFor(() => expect(told.mock.lastCall).toEqual([false]));

    // Shared again, as when its disk is back, they come in their turn.
    await setShared(true);
    await waitFor(() => expect(told.mock.lastCall).toEqual([true]));
    await press('⇧⌘T');
    await waitFor(() => expect(onScreen()).toBe(RSS));
    await press('⇧⌘T');
    await waitFor(() => expect(onScreen()).toBe(POSTS));
    unmount();
  });

  it('opens one the list does not know of in the folder it was in', async () => {
    const id = openTab(UNREAD, WEBSITE);
    const { unmount } = await show();
    act(() => requestCloseTab(id));
    await press('⇧⌘T');
    await waitFor(() => expect(onScreen()).toBe(UNREAD));
    expect(store().tabs[store().active[1] ?? '']?.cwd).toBe(WEBSITE);
    unmount();
  });

  it('takes the keyboard along from the list’s search', async () => {
    const id = openTab(SPEED);
    const { user, unmount } = await show();
    act(() => requestCloseTab(id));
    const field = screen.getByRole('searchbox', { name: '搜尋對話' });
    await user.click(field);
    await press('⇧⌘T', field);
    await waitFor(() => expect(onScreen()).toBe(SPEED));
    expect(field).not.toHaveFocus();
    expect(requestTerminalFocus).toHaveBeenLastCalledWith(store().active[1], expect.anything());
    unmount();
  });
});

describe('the ＋ menu and the menu bar', () => {
  it('have the item gray until there is one to open', async () => {
    const id = openTab(SPEED);
    const { user, told, unmount } = await show();
    expect(await item(user)).toHaveAttribute('aria-disabled', 'true');
    expect(told.mock.lastCall).toEqual([false]);
    await user.keyboard('{Escape}');

    act(() => requestCloseTab(id));
    expect(told.mock.lastCall).toEqual([true]);
    const offered = await item(user);
    expect(offered).not.toHaveAttribute('aria-disabled');
    expect(offered).toHaveTextContent('⇧⌘T');
    await user.click(offered);
    await waitFor(() => expect(onScreen()).toBe(SPEED));
    expect(told.mock.lastCall).toEqual([false]);
    unmount();
  });

  it('go by the account on screen alone', async () => {
    const mine = openTab(SPEED);
    const { told, unmount } = await show();
    act(() => requestCloseTab(mine));
    expect(told.mock.lastCall).toEqual([true]);
    // Off the page, nothing is there to open it.
    unmount();
    expect(told.mock.lastCall).toEqual([false]);
  });

  it('do not offer what the app closed itself', async () => {
    const id = openTab(SPEED);
    const { told, unmount } = await show();
    act(() => closeTab(id));
    expect(told.mock.calls).toEqual([[false]]);
    unmount();
  });
});
