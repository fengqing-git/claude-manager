// What the review of the first sidebar found: one conversation never runs in two tabs, every way
// of taking one up asks the same questions, failures and narrow cards behave, and a search leaves
// what the person keeps alone.
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { revealProject, useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const APP = '/Users/me/Developer/app';
const PAPERS = '/Users/me/Research/papers';
const SPEED = '0192f7a0-0006-7000-8001-000000000005';
const SITE = '0192f7a0-0006-7000-8001-000000000011';
const work = sampleInstance('work');
const research = sampleInstance('research');

function connect() {
  return createMockConnection({ live: false, latency: 0, sampleConversations: true });
}

function render(view = work, connection = connect()) {
  return renderWithProviders(<TerminalArea view={view} />, { connection });
}

const list = () => screen.findByRole('treegrid', { name: '對話列表' });
const tabs = (slot = 1) => useTerminalStore.getState().order[slot] ?? [];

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
  toastQueue.clear();
  vi.restoreAllMocks();
});

describe('one conversation, one running tab', () => {
  it('brings the running tab up rather than start the conversation again in another', async () => {
    const store = useTerminalStore.getState();
    const ended = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    store.updateTab(ended, { phase: 'exited' });
    const running = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    store.updateTab(running, { phase: 'ready' });
    const shell = store.openTab(1, 'shell', APP);
    store.updateTab(shell, { phase: 'ready' });
    const { user, unmount } = render();
    const tree = await list();
    // The conversation's own row is the running tab's; the ended one keeps a row of its own.
    const rows = await within(tree).findAllByRole('row', { name: /^首頁載入速度/ });
    expect(rows).toHaveLength(2);
    const endedRow = rows.find((row) => row.dataset.tab === ended) as HTMLElement;
    await user.click(within(endedRow).getByText('首頁載入速度'));
    await waitFor(() => expect(useTerminalStore.getState().active[1]).toBe(running));
    expect(tabs()).toHaveLength(3);
    unmount();
  });
});

describe('taking a conversation up, by any way', () => {
  it('asks to start a stopped account from the menu too, then forks after the answer', async () => {
    const { user, unmount } = render(research);
    const tree = await list();
    const row = await within(tree).findByRole('row', { name: /^第三章的圖表重畫/ });
    row.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    await user.click(await screen.findByRole('menuitem', { name: '複製成新對話' }));
    const dialog = await screen.findByRole('alertdialog', { name: '要啟動「Research」嗎？' });
    expect(tabs(4)).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: '啟動並接續' }));
    await waitFor(() => expect(tabs(4)).toHaveLength(1));
    const [opened] = tabs(4);
    expect(useTerminalStore.getState().tabs[opened ?? '']).toMatchObject({ fork: true });
    unmount();
  });

  it('takes an ended tab up again from the menu only after the account is told to start', async () => {
    const chart = '0192f7a0-0006-7000-8004-000000000002';
    const store = useTerminalStore.getState();
    const ended = store.openTab(4, 'claude', PAPERS, { chat: true, resume: chart });
    store.updateTab(ended, { phase: 'exited', endedByStop: true });
    const { user, unmount } = render(research);
    const tree = await list();
    const row = await within(tree).findByRole('row', { name: /^第三章的圖表重畫/ });
    row.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    await user.click(await screen.findByRole('menuitem', { name: '接續對話' }));
    const dialog = await screen.findByRole('alertdialog', { name: '要啟動「Research」嗎？' });
    expect(tabs(4)).toEqual([ended]);
    await user.click(within(dialog).getByRole('button', { name: '啟動並接續' }));
    await waitFor(() => expect(tabs(4)).not.toContain(ended));
    const [again] = tabs(4);
    expect(useTerminalStore.getState().tabs[again ?? '']).toMatchObject({ resume: chart });
    unmount();
  });

  it('asks where else it is open after the account was told to start', async () => {
    const { user, unmount } = render(research);
    const tree = await list();
    await user.click(await within(tree).findByText('在這台 Mac 開著的對話'));
    const start = await screen.findByRole('alertdialog', { name: '要啟動「Research」嗎？' });
    await user.click(within(start).getByRole('button', { name: '啟動並接續' }));
    expect(
      await screen.findByRole('alertdialog', { name: '這段對話正在這台 Mac 上使用中' }),
    ).toBeInTheDocument();
    expect(tabs(4)).toEqual([]);
    unmount();
  });

  it('checks each row on its own, so a second one chosen meanwhile opens too', async () => {
    const { user, unmount } = render();
    const tree = await list();
    await within(tree).findByText('首頁載入速度');
    await user.click(within(tree).getByText('首頁載入速度'));
    await user.click(within(tree).getByText('修正 RSS 的日期格式'));
    await waitFor(() => expect(tabs()).toHaveLength(2));
    expect(tabs().map((id) => useTerminalStore.getState().tabs[id]?.resume)).toEqual(
      expect.arrayContaining([SPEED, SITE]),
    );
    unmount();
  });
});

describe('when the list cannot be read', () => {
  it('says so and offers to try again', async () => {
    const connection = connect();
    const call = connection.client.call.bind(connection.client);
    vi.spyOn(connection.client, 'call').mockImplementation((method, params) =>
      method === 'conversations.index'
        ? Promise.reject(new Error('no list'))
        : call(method, params as never),
    );
    const { unmount } = render(work, connection);
    expect(await screen.findByText('讀不到對話列表。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重試' })).toBeInTheDocument();
    unmount();
  });

  it('reads the list again once the daemon is back', async () => {
    const connection = connect();
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = render(work, connection);
    await list();
    const reads = () => call.mock.calls.filter(([method]) => method === 'conversations.index');
    await waitFor(() => expect(reads().length).toBeGreaterThan(0));
    const before = reads().length;
    act(() => connection.scenarios.dropConnection(20));
    await waitFor(() => expect(reads().length).toBeGreaterThan(before), { timeout: 3000 });
    unmount();
  });
});

describe('showing a project from the start screen', () => {
  it('brings the list out over a narrow card and goes to the project', async () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(520);
    const { unmount } = render();
    await screen.findByRole('button', { name: '顯示對話列表' });
    expect(screen.queryByRole('treegrid')).toBeNull();
    act(() => revealProject(work.instance.id, '/Users/me/Developer/website'));
    const tree = await list();
    await waitFor(() =>
      expect(document.activeElement).toBe(within(tree).getByRole('row', { name: /^website，/ })),
    );
    expect(useSidebarStore.getState().reveal).toBeNull();
    unmount();
  });

  it('forgets a request the list could not show at the time', async () => {
    useSidebarStore.setState({
      reveal: { account: work.instance.id, project: PAPERS, at: Date.now() - 60_000 },
    });
    const { unmount } = render();
    await list();
    await waitFor(() => expect(useSidebarStore.getState().reveal).toBeNull());
    expect(useSidebarStore.getState().more[work.instance.id]?.[PAPERS]).toBeUndefined();
    unmount();
  });
});

describe('searching', () => {
  it('finds a whole project by its name alone', async () => {
    const { user, unmount } = render();
    await list();
    await user.type(screen.getByRole('searchbox', { name: '搜尋對話' }), 'website');
    const tree = await list();
    await waitFor(() =>
      expect(within(tree).getByRole('row', { name: /^修正 RSS 的日期格式/ })).toBeInTheDocument(),
    );
    expect(within(tree).getByRole('row', { name: /^換成新的字型/ })).toBeInTheDocument();
    unmount();
  });

  it('folds a project only for the search, leaving the kept folds as they were', async () => {
    const { user, unmount } = render();
    await list();
    await user.type(screen.getByRole('searchbox', { name: '搜尋對話' }), 'website');
    const tree = await list();
    const project = await within(tree).findByRole('row', { name: /^website，/ });
    await user.click(within(project).getByRole('button', { name: /收合/ }));
    await waitFor(() => expect(within(tree).queryByRole('row', { name: /^修正 RSS/ })).toBeNull());
    expect(useSidebarStore.getState().projects[work.instance.id]).toBeUndefined();
    await user.clear(screen.getByRole('searchbox', { name: '搜尋對話' }));
    expect(await within(tree).findByRole('row', { name: /^修正 RSS/ })).toBeInTheDocument();
    unmount();
  });
});

describe('dragging a project', () => {
  it('puts it back when the window loses the focus mid-drag', async () => {
    const connection = connect();
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = render(work, connection);
    const tree = await list();
    const project = await within(tree).findByRole('row', { name: /^website，/ });
    const at = { pointerId: 3, button: 0, clientX: 40, isPrimary: true };
    fireEvent.pointerDown(project, { ...at, clientY: 100 });
    fireEvent(window, new PointerEvent('pointermove', { ...at, clientY: 60, bubbles: true }));
    expect(document.querySelector('[class*="ghost"]')).not.toBeNull();
    fireEvent(window, new Event('blur'));
    expect(document.querySelector('[class*="ghost"]')).toBeNull();
    fireEvent(window, new PointerEvent('pointerup', { ...at, clientY: 60, bubbles: true }));
    expect(call.mock.calls.some(([method]) => method === 'conversations.arrangeProjects')).toBe(
      false,
    );
    unmount();
  });
});
