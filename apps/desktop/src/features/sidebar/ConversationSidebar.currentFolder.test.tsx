import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
/** A conversation of `app`, about how fast its first page loads. */
const SPEED = '0192f7a0-0006-7000-8001-000000000005';
const work = sampleInstance('work');
const personal = sampleInstance('personal');

const connect = () => createMockConnection({ live: false, latency: 0, sampleConversations: true });

function render(view = work, connection = connect()) {
  return renderWithProviders(<TerminalArea view={view} />, { connection });
}

// The first one of the file waits for the modules too.
const list = () => screen.findByRole('treegrid', { name: '對話列表' }, { timeout: 5000 });
const rowOf = (tree: HTMLElement, name: RegExp) => within(tree).findByRole('row', { name });
const marked = (tree: HTMLElement) =>
  [...tree.querySelectorAll<HTMLElement>('[data-current-folder]')].map(
    (row) => row.dataset.project,
  );
const onScreen = (tree: HTMLElement) => tree.querySelector<HTMLElement>('[data-current]');
const openTabs = (slot = 1) => {
  const { order, tabs } = useTerminalStore.getState();
  return (order[slot] ?? []).flatMap((id) => tabs[id] ?? []);
};

type User = ReturnType<typeof renderWithProviders>['user'];

/** ＋, then its first item, once that says it goes to `folder`. */
async function newConversation(user: User, folder: string) {
  await user.click(screen.getByRole('button', { name: '新增對話或 Shell' }));
  const menu = await screen.findByRole('menu', { name: '新增對話或 Shell' });
  const item = within(menu).getByRole('menuitem', { name: /^新增 Claude 對話(?!（)/ });
  await waitFor(() => expect(item.querySelector('.place')).toHaveTextContent(folder));
  await user.click(item);
}

afterEach(() => {
  setUiPreferences({ conversationsCollapsed: false, conversationsWidth: null });
  useSidebarStore.setState({
    projects: {},
    folded: {},
    seen: {},
    more: {},
    query: {},
    reveal: null,
  });
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
  useTerminalStore.setState({ recentFolders: [] });
  toastQueue.clear();
});

describe('the current folder in the conversation list', () => {
  it('is the folder pressed, folded or not, and ＋ opens in it', async () => {
    const { user, unmount } = render();
    const tree = await list();
    const website = await rowOf(tree, /^website，/);
    expect(marked(tree)).toEqual([]);

    // Folds it: chosen all the same, and said to a screen reader.
    await user.click(within(website).getByText('website'));
    expect(website).toHaveAttribute('aria-expanded', 'false');
    expect(marked(tree)).toEqual([WEBSITE]);
    expect(website).toHaveAccessibleName(/^website，目前的資料夾，\d+ 段對話$/);
    expect(within(website).getByTitle(/新對話會在這裡開始$/)).toBeInTheDocument();

    await newConversation(user, 'website');
    await waitFor(() => expect(openTabs()).toMatchObject([{ kind: 'claude', cwd: WEBSITE }]));
    // The folder opens again, so the new conversation is in sight, under it.
    await waitFor(() => expect(website).toHaveAttribute('aria-expanded', 'true'));
    expect(onScreen(tree)).toHaveAttribute('data-tab', openTabs()[0]?.id);
    expect(marked(tree)).toEqual([WEBSITE]);

    // Folding it once more is the person's choice: it stays folded.
    await user.click(within(website).getByText('website'));
    expect(website).toHaveAttribute('aria-expanded', 'false');
    expect(website).toHaveAttribute('data-holds-current');
    unmount();
  });

  it('is the one whose arrow or keys folded it too, but not one only passed over', async () => {
    const { user, unmount } = render();
    const tree = await list();
    const website = await rowOf(tree, /^website，/);
    await user.click(within(website).getByRole('button', { name: /收合/ }));
    expect(marked(tree)).toEqual([WEBSITE]);

    const app = await rowOf(tree, /^app，Developer，/);
    act(() => app.focus());
    expect(marked(tree)).toEqual([WEBSITE]);
    await user.keyboard('{Enter}');
    expect(app).toHaveAttribute('aria-expanded', 'false');
    expect(marked(tree)).toEqual([APP]);

    act(() => website.focus());
    await user.keyboard('{ArrowRight}');
    expect(website).toHaveAttribute('aria-expanded', 'true');
    expect(marked(tree)).toEqual([WEBSITE]);
    unmount();
  });

  it('is the folder of the conversation opened, and again when its row is pressed again', async () => {
    const { user, unmount } = render();
    const tree = await list();
    await user.click(await within(tree).findByText('首頁載入速度'));
    await waitFor(() => expect(marked(tree)).toEqual([APP]));
    // Both are told apart: the folder is marked, the conversation is the one selected.
    expect(onScreen(tree)).toHaveAccessibleName(/^首頁載入速度，/);
    expect(onScreen(tree)).toHaveAttribute('aria-selected', 'true');
    expect(onScreen(tree)).not.toHaveAttribute('data-current-folder');

    await user.click(within(await rowOf(tree, /^website，/)).getByText('website'));
    expect(marked(tree)).toEqual([WEBSITE]);
    await user.click(within(tree).getByText('首頁載入速度'));
    expect(marked(tree)).toEqual([APP]);
    expect(openTabs()).toHaveLength(1);
    unmount();
  });

  it('follows Return on another conversation while one is on screen', async () => {
    const { user, unmount } = render();
    const tree = await list();
    await user.click(await within(tree).findByText('首頁載入速度'));
    await waitFor(() => expect(openTabs()).toHaveLength(1));
    const rss = await rowOf(tree, /^修正 RSS/);
    act(() => rss.focus());
    await user.keyboard('{Enter}');
    await waitFor(() => expect(openTabs()).toHaveLength(2));
    await waitFor(() => expect(marked(tree)).toEqual([WEBSITE]));
    expect(rss).toHaveAttribute('data-current');
    unmount();
  });

  it('is the project of a conversation that runs in a worktree, not that worktree', async () => {
    // As a sub-session of a conversation in a worktree is taken up.
    useTerminalStore.getState().openTab(1, 'claude', `${APP}/.claude/worktrees/fix-login`, {
      chat: true,
      resume: SPEED,
    });
    const { user, unmount } = render();
    const tree = await list();
    await waitFor(() => expect(marked(tree)).toEqual([APP]));
    await user.click(await within(tree).findByText('首頁載入速度'));
    expect(marked(tree)).toEqual([APP]);
    await newConversation(user, 'app');
    await waitFor(() => expect(openTabs()).toHaveLength(2));
    expect(openTabs().map((tab) => tab.cwd)).toContain(APP);
    expect(marked(tree)).toEqual([APP]);
    unmount();
  });

  it('is a folder made inside this computer’s own when that one is pressed', async () => {
    const connection = connect();
    const home = await connection.client.call('folder.workspace', { instance: ids.work });
    const inside = `${home.path}/my-app`;
    const store = useTerminalStore.getState();
    store.openTab(1, 'shell', inside);
    store.openTab(1, 'shell', home.path);
    const { user, unmount } = render(work, connection);
    const tree = await list();
    await waitFor(() => expect(marked(tree)).toEqual([home.path]));
    const folder = await waitFor(() => {
      const row = tree.querySelector<HTMLElement>(`[data-project="${inside}"]`);
      if (!row) throw new Error('not listed yet');
      return row;
    });
    act(() => folder.focus());
    await user.keyboard('{Enter}');
    expect(marked(tree)).toEqual([inside]);
    await newConversation(user, 'my-app');
    await waitFor(() => expect(openTabs()).toHaveLength(3));
    expect(openTabs().filter((tab) => tab.cwd === inside)).toHaveLength(2);
    unmount();
  });

  it('is kept for each account by itself', async () => {
    const first = render();
    const tree = await list();
    await first.user.click(within(await rowOf(tree, /^website，/)).getByText('website'));
    first.unmount();

    const other = render(personal);
    const theirs = await list();
    await within(theirs).findAllByRole('row');
    expect(marked(theirs)).not.toContain(WEBSITE);
    other.unmount();

    const back = render();
    const again = await list();
    await waitFor(() => expect(marked(again)).toEqual([WEBSITE]));
    back.unmount();
  });

  it('goes back to this computer when the folder is no longer shared', async () => {
    const connection = connect();
    const { user, unmount } = render(work, connection);
    const tree = await list();
    await user.click(within(await rowOf(tree, /^website，/)).getByText('website'));
    expect(marked(tree)).toEqual([WEBSITE]);
    const shared = await connection.client.call('folder.list', null);
    const website = shared.find((folder) => folder.path === WEBSITE);
    await act(() =>
      connection.client.call('folder.setAccess', {
        id: website?.id ?? '',
        instances: [ids.personal],
      }),
    );
    await waitFor(() => expect(marked(tree)).toEqual([]));
    await newConversation(user, '這臺電腦');
    await waitFor(() =>
      expect(openTabs()).toMatchObject([{ cwd: expect.stringMatching(/\/Claude Manager\/Work$/) }]),
    );
    // Its row is marked as soon as the list has one.
    await waitFor(() => expect(marked(tree)).toEqual([openTabs()[0]?.cwd]));
    unmount();
  });

  it('is this computer for a folder that is only in the sandbox', async () => {
    const { user, unmount } = render();
    const tree = await list();
    const scratch = await rowOf(tree, /^scratch，/);
    await user.click(within(scratch).getByText('scratch'));
    expect(marked(tree)).toEqual([]);
    await newConversation(user, '這臺電腦');
    unmount();
  });

  it('names a folder made inside this computer’s own by itself, so the two are told apart', async () => {
    const connection = connect();
    const own = await connection.client.call('folder.workspace', { instance: ids.work });
    const store = useTerminalStore.getState();
    for (const path of [own.path, `${own.path}/my-app`]) {
      store.updateTab(store.openTab(1, 'claude', path, { chat: true }), { phase: 'ready' });
    }
    const { unmount } = render(work, connection);
    const tree = await list();
    const inside = await rowOf(tree, /^my-app，目前的資料夾，1 段對話$/);
    expect(inside.querySelector('svg.lucide-monitor')).toBeNull();
    const outside = await rowOf(tree, /^這臺電腦，\d+ 段對話$/);
    expect(outside.querySelector('svg.lucide-monitor')).not.toBeNull();
    unmount();
  });

  it('opens a folded folder for a shell from the keyboard, also while the list was away', async () => {
    useSidebarStore.setState({ projects: { [work.instance.id]: { [APP]: false } } });
    setUiPreferences({ conversationsCollapsed: true });
    const { unmount } = render();
    await screen.findByRole('button', { name: '顯示對話列表' });
    act(() => {
      useTerminalStore.getState().openTab(1, 'shell', APP);
    });
    act(() => setUiPreferences({ conversationsCollapsed: false }));
    const tree = await list();
    const app = await rowOf(tree, /^app，Developer，/);
    await waitFor(() => expect(app).toHaveAttribute('aria-expanded', 'true'));
    expect(onScreen(tree)).toHaveAttribute('data-tab', openTabs()[0]?.id);
    unmount();
  });

  it('leaves a folder folded when a conversation in it is only brought back on screen', async () => {
    const store = useTerminalStore.getState();
    const first = store.openTab(1, 'shell', APP);
    store.openTab(1, 'shell', WEBSITE);
    useSidebarStore.setState({ projects: { [work.instance.id]: { [APP]: false } } });
    const { unmount } = render();
    const tree = await list();
    const app = await rowOf(tree, /^app，Developer，/);
    act(() => useTerminalStore.getState().activateTab(1, first));
    await waitFor(() => expect(marked(tree)).toEqual([APP]));
    expect(app).toHaveAttribute('aria-expanded', 'false');
    expect(app).toHaveAttribute('data-holds-current');
    unmount();
  });
});
