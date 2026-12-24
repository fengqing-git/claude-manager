import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { unplugged } from '@/features/accounts/disk/missingDiskTestKit';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { actAsViewer, patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { InstanceView } from '@/ipc/types';
import { movingAccount } from '@/test/disks';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useSidebarStore } from './sidebarStore';
import { forgetGivenOrders } from './useProjectOrder';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const APP = '/Users/me/Developer/app';
const SPEED = '0192f7a0-0006-7000-8001-000000000005';
const work = sampleInstance('work');
const research = sampleInstance('research');

function render(
  view = work,
  phoneChat: 'off' | 'terminal' | 'expired' = 'off',
  pluginChat: 'off' | 'idle' = 'off',
) {
  const connection = createMockConnection({
    live: false,
    latency: 0,
    sampleConversations: true,
    phoneChat,
    pluginChat,
  });
  return renderWithProviders(<TerminalArea view={view} />, { connection });
}

const list = () => screen.findByRole('treegrid', { name: '對話列表' });
const label = (row: HTMLElement) => row.getAttribute('aria-label') ?? '';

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
  forgetGivenOrders();
});

describe('the conversation sidebar', () => {
  it('lists every conversation by project, the pinned ones first, none of them started', async () => {
    const { unmount } = render();
    const tree = await list();
    await within(tree).findAllByRole('row');
    const rows = tree.querySelectorAll<HTMLElement>('[role="row"][data-key]');
    expect(screen.getByText('置頂')).toBeInTheDocument();
    expect(label(rows[0] as HTMLElement)).toBe('部落格文章列表分頁，website，未執行');
    // Two folders named app: each says which it is.
    expect(within(tree).getByRole('row', { name: /^app，Developer，/ })).toBeInTheDocument();
    expect(within(tree).getByRole('row', { name: /^app，acme，/ })).toBeInTheDocument();
    // Sub-sessions nest under the conversation they came from, at any depth.
    expect(within(tree).getByRole('row', { name: /^補 session\.rs/ })).toHaveAttribute(
      'aria-level',
      '4',
    );
    expect(useTerminalStore.getState().order[1] ?? []).toEqual([]);
    unmount();
  });

  it('says who started a conversation another account began, and which run elsewhere', async () => {
    const { unmount } = render();
    const tree = await list();
    expect(
      await within(tree).findByRole('row', { name: /^深色模式按鈕對比不足/ }),
    ).toHaveAccessibleName('深色模式按鈕對比不足，執行中，來自 Personal');
    expect(within(tree).getByRole('row', { name: /^付款流程太亂了/ })).toHaveAccessibleName(
      /來自 Mac$/,
    );
    unmount();
  });

  it('continues one that is not running in a new tab of its project, by its session', async () => {
    const { user, unmount } = render();
    const tree = await list();
    await user.click(await within(tree).findByText('首頁載入速度'));
    await waitFor(() => expect(useTerminalStore.getState().order[1]).toHaveLength(1));
    const [tabId] = useTerminalStore.getState().order[1] ?? [];
    expect(useTerminalStore.getState().tabs[tabId ?? '']).toMatchObject({
      cwd: APP,
      chat: true,
      resume: SPEED,
    });
    expect(useTerminalStore.getState().tabs[tabId ?? '']?.fork).toBeUndefined();
    unmount();
  });

  it('marks one the phone started as running and waiting, and opens it without asking', async () => {
    const { user, unmount } = render(work, 'terminal');
    const tree = await list();
    const row = await within(tree).findByRole('row', {
      name: '修正登入後 token 過期被登出的問題，執行中，在電腦的終端機等你，來自 手機',
    });
    expect(row.querySelector('[data-origin="phone"]')).not.toBeNull();
    // Its `claude` runs in the account's Linux, but no second one starts: nothing to ask.
    await user.click(within(row).getByText('修正登入後 token 過期被登出的問題'));
    await waitFor(() => expect(useTerminalStore.getState().order[1]).toHaveLength(1));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    const [tabId] = useTerminalStore.getState().order[1] ?? [];
    expect(useTerminalStore.getState().tabs[tabId ?? '']).toMatchObject({
      resume: '00000000-0000-4000-8000-000000000001',
    });
    unmount();
  });

  it('marks a folded folder while one the phone started waits in it, and says so', async () => {
    const { user, unmount } = render(work, 'terminal');
    const tree = await list();
    await within(tree).findByRole('row', { name: /^修正登入後 token .*在電腦的終端機等你/ });
    const folder = within(tree).getByRole('row', { name: /^app，Developer，/ });
    const mark = () => folder.querySelector('[data-activity]')?.getAttribute('data-activity');
    expect(mark()).toBeUndefined();
    expect(label(folder)).toMatch(/段對話$/);
    await user.click(within(folder).getByText('app'));
    expect(folder).toHaveAttribute('aria-expanded', 'false');
    expect(mark()).toBe('waiting');
    expect(label(folder)).toMatch(/段對話，有對話等你回答$/);
    unmount();
  });

  it('marks a folded folder while one in it waits for a sign-in, and says so', async () => {
    const { openTab, updateTab } = useTerminalStore.getState();
    const tabId = openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    const error = apiError('engine_signed_out', 'no', { engine: 'cli' });
    updateTab(tabId, { phase: 'failed', error });
    const { user, unmount } = render();
    const tree = await list();
    await within(tree).findByRole('row', { name: /^首頁載入速度，.*，等你回答$/ });
    const folder = within(tree).getByRole('row', { name: /^app，Developer，/ });
    expect(folder.querySelector('[data-activity]')).toBeNull();
    expect(label(folder)).toMatch(/段對話$/);
    await user.click(within(folder).getByText('app'));
    expect(folder).toHaveAttribute('aria-expanded', 'false');
    expect(folder.querySelector('[data-activity]')).toHaveAttribute('data-activity', 'waiting');
    expect(label(folder)).toMatch(/段對話，有對話等你回答$/);
    unmount();
  });

  it('says which plugin opened one it runs, and opens it without asking', async () => {
    const { user, unmount } = render(work, 'off', 'idle');
    const tree = await list();
    const row = await within(tree).findByRole('row', {
      name: '列出還沒做完的 TODO，執行中，插件「提示詞片語庫」開的',
    });
    const badge = row.querySelector('[data-origin="plugin"]');
    expect(badge?.textContent).toBe('提示詞片語庫');
    expect(badge?.getAttribute('title')).toBe('插件「提示詞片語庫」開的');
    await user.click(within(row).getByText('列出還沒做完的 TODO'));
    await waitFor(() => expect(useTerminalStore.getState().order[1]).toHaveLength(1));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    const [tabId] = useTerminalStore.getState().order[1] ?? [];
    expect(useTerminalStore.getState().tabs[tabId ?? '']).toMatchObject({
      resume: '0192f7a0-0006-7000-8001-000000000f01',
    });
    unmount();
  });

  it('says when what the phone’s conversation waits on moved to the terminal by itself', async () => {
    const { unmount } = render(work, 'expired');
    const tree = await list();
    const row = await within(tree).findByRole('row', {
      name: '修正登入後 token 過期被登出的問題，執行中，已轉到電腦的終端機，來自 手機',
    });
    expect(row.querySelector('[data-row-title]')?.getAttribute('title')).toContain(
      '已轉到電腦的終端機',
    );
    unmount();
  });

  it('says so of an open tab too, until the terminal is shown', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', APP, { chat: true });
    useTerminalStore.getState().updateTab(tabId, { phase: 'ready' });
    actAsViewer();
    // A question nobody answered in time moved to the terminal's own dialog.
    showChat(tabId, { attention: { reason: 'question', message: '', isExpired: true } });
    const { unmount } = render();
    const tree = await list();
    const row = () => tree.querySelector(`[data-tab="${tabId}"]`) as HTMLElement;
    await waitFor(() => expect(label(row())).toContain('已轉到電腦的終端機'));
    act(() => {
      useChatStore.getState().showPane(tabId, 'terminal');
      patchChat(tabId, { attention: null });
    });
    await waitFor(() => expect(label(row())).not.toContain('已轉到電腦的終端機'));
    unmount();
  });

  it('takes one of a stopped account up without asking, as 「＋」 starts a new one', async () => {
    const { user, unmount } = render(research);
    const tree = await list();
    await user.click(await within(tree).findByText('第三章的圖表重畫'));
    await waitFor(() => expect(useTerminalStore.getState().order[4]).toHaveLength(1));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    const [tabId] = useTerminalStore.getState().order[4] ?? [];
    expect(useTerminalStore.getState().tabs[tabId ?? '']).toMatchObject({
      resume: '0192f7a0-0006-7000-8004-000000000002',
    });
    unmount();
  });

  it.each([
    [
      'the company keeps it stopped here',
      { ...research, status: { ...research.status, copyRestricted: true, copyBlocked: true } },
    ],
    ['its disk is missing', unplugged()],
    ['its sandbox moves', movingAccount(research, 'copying')],
  ])('says why instead in an account that can’t start: %s', async (_, view) => {
    const { user, unmount } = render(view);
    const tree = await list();
    await user.click(await within(tree).findByText('第三章的圖表重畫'));
    const dialog = await screen.findByRole('alertdialog', { name: '無法啟動「Research」' });
    await user.click(within(dialog).getByRole('button', { name: '關閉' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(useTerminalStore.getState().order[4] ?? []).toEqual([]);
    unmount();
  });

  it('has nothing left to say once the account can start', async () => {
    let show: (view: InstanceView) => void = () => {};
    function Area() {
      const [view, setView] = useState(unplugged());
      show = setView;
      return <TerminalArea view={view} />;
    }
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const { user, unmount } = renderWithProviders(<Area />, { connection });
    const tree = await list();
    await user.click(await within(tree).findByText('第三章的圖表重畫'));
    await screen.findByRole('alertdialog', { name: '無法啟動「Research」' });
    act(() => show(research));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    act(() => show(unplugged()));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('finds conversations across projects by what they are about', async () => {
    const { user, unmount } = render();
    await list();
    await user.type(screen.getByRole('searchbox', { name: '搜尋對話' }), 'session.rs');
    const tree = await list();
    await waitFor(() =>
      expect([...tree.querySelectorAll<HTMLElement>('[role="row"][data-key]')].map(label)).toEqual([
        // While searching, a project counts what was found in it.
        'app，Developer，1 段對話',
        '修正登入後 token 過期被登出的問題，未執行',
        '檢查其他呼叫 refresh 的地方，未執行',
        '補 session.rs 的邊界情況，未執行',
      ]),
    );
    expect(within(tree).getByText('session.rs').tagName).toBe('MARK');
    await user.clear(screen.getByRole('searchbox', { name: '搜尋對話' }));
    await user.type(screen.getByRole('searchbox', { name: '搜尋對話' }), 'zzz');
    expect(await screen.findByText('找不到符合「zzz」的對話。')).toBeInTheDocument();
    unmount();
  });

  it('folds a project away and remembers it', async () => {
    const { user, unmount } = render();
    const tree = await list();
    const website = await within(tree).findByRole('row', { name: /^website，/ });
    await user.click(within(website).getByRole('button', { name: /收合/ }));
    expect(
      useSidebarStore.getState().projects[work.instance.id]?.['/Users/me/Developer/website'],
    ).toBe(false);
    expect(within(tree).queryByRole('row', { name: /^修正 RSS/ })).toBeNull();
    unmount();
  });

  it('moves a project down with the keyboard, and the daemon keeps the order', async () => {
    const { user, unmount } = render();
    const tree = await list();
    const projects = () =>
      within(tree)
        .getAllByRole('row')
        .filter((row) => row.getAttribute('aria-expanded') !== null && row.dataset.project)
        .map((row) => row.dataset.project);
    const before = await waitFor(() => {
      const found = projects();
      expect(found.length).toBeGreaterThan(3);
      return found;
    });
    within(tree)
      .getByRole('row', { name: /^app，Developer，/ })
      .focus();
    await user.keyboard('{Alt>}{ArrowDown}{/Alt}');
    await waitFor(() => expect(projects().slice(0, 2)).toEqual([before[1], before[0]]));
    expect(await screen.findByText(/已將「app」移到第 2 個/)).toBeInTheDocument();
    unmount();
  });

  it('goes by where a folder was put for the tab keys and the menu, one only a tab knows of too', async () => {
    const store = useTerminalStore.getState();
    const shell = store.openTab(1, 'shell', '/Users/me/Developer/fresh');
    const speed = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    const { user, unmount } = render();
    const tree = await list();
    await within(tree).findByRole('row', { name: /^app，Developer，/ });
    const fresh = () => within(tree).getByRole('row', { name: /^fresh，/ });
    const order = () => useTerminalStore.getState().order[1];
    expect(order()).toEqual([shell, speed]);
    fresh().focus();
    await user.keyboard('{Alt>}{ArrowDown}{/Alt}');
    await waitFor(() => expect(order()).toEqual([speed, shell]));
    fresh().focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    const up = await screen.findByRole('menuitem', { name: /^上移/ });
    expect(up).not.toHaveAttribute('aria-disabled', 'true');
    unmount();
  });

  it('offers to continue a conversation with no tab, and nothing to close', async () => {
    const { user, unmount } = render();
    const tree = await list();
    const row = await within(tree).findByRole('row', { name: /^首頁載入速度/ });
    row.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    const menu = await screen.findByRole('menu', { name: '首頁載入速度' });
    expect(within(menu).getByRole('menuitem', { name: '接續對話' })).toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: '關閉分頁' })).toBeNull();
    expect(within(menu).getByRole('menuitem', { name: '刪除對話…' })).toBeInTheDocument();
    unmount();
  });

  it('keeps a conversation listed, not running, once its tab is closed', async () => {
    const { user, unmount } = render();
    const tree = await list();
    await user.click(await within(tree).findByText('首頁載入速度'));
    const row = () => within(tree).getByRole('row', { name: /^首頁載入速度/ });
    await waitFor(() => expect(row()).toHaveAccessibleName(/執行中|正在啟動/));
    const [tabId] = useTerminalStore.getState().order[1] ?? [];
    useTerminalStore.getState().closeTab(tabId ?? '');
    await waitFor(() => expect(row()).toHaveAccessibleName('首頁載入速度，未執行'));
    unmount();
  });

  it('marks a conversation that changed since it was last seen', async () => {
    useSidebarStore.setState({ seen: { [work.instance.id]: { since: 0, at: {} } } });
    const { unmount } = render();
    const tree = await list();
    expect(await within(tree).findByRole('row', { name: /^首頁載入速度/ })).toHaveAccessibleName(
      '首頁載入速度，未執行，有新內容',
    );
    unmount();
  });
});
