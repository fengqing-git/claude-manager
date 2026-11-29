// Conversations that ran headless (`claude -p`: scripts, tasks other accounts hand out) stay out
// of the lists until the person asks for them, per account.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { NO_HISTORY, useHistoryStore } from '@/features/claudeChat/history/historyStore';
import { RecentSessions } from '@/features/claudeChat/history/RecentSessions';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { mockSessionId } from '@/ipc/mock/scripts/chatHistory';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ListEmpty } from './SidebarStates';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const APP = '/Users/me/Developer/app';
const SCRIPT = '0192f7a0-0006-7000-8001-000000000097';
const work = sampleInstance('work');

function render() {
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  return renderWithProviders(<TerminalArea view={work} />, { connection });
}

const list = () => screen.findByRole('treegrid', { name: '對話列表' });

afterEach(() => {
  setUiPreferences({ conversationsCollapsed: false, conversationsWidth: null });
  useSidebarStore.setState({ showHeadless: {}, projects: {}, folded: {}, query: {}, more: {} });
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
  for (const tab of Object.keys(useHistoryStore.getState().tabs)) {
    useHistoryStore.getState().remove(tab);
  }
});

describe('the sidebar and conversations that ran headless', () => {
  it('leaves them out until asked, then marks them, remembered for the account', async () => {
    const { user, unmount } = render();
    const tree = await list();
    await within(tree).findByRole('row', { name: /^首頁載入速度/ });
    expect(within(tree).queryByRole('row', { name: /^每晚的相依套件檢查/ })).toBeNull();
    expect(
      within(tree).queryByRole('row', { name: /^Call the tool mcp__team__delegate/ }),
    ).toBeNull();

    await user.click(screen.getByRole('button', { name: '篩選對話' }));
    const option = await screen.findByRole('menuitemcheckbox', { name: /顯示背景對話/ });
    expect(option).toHaveAttribute('aria-checked', 'false');
    expect(option).toHaveTextContent('目前隱藏 2 段');
    await user.click(option);

    const row = await within(tree).findByRole('row', { name: /^每晚的相依套件檢查/ });
    expect(row).toHaveAccessibleName('每晚的相依套件檢查，背景對話，未執行');
    expect(within(row).getByText('背景')).toBeInTheDocument();
    expect(useSidebarStore.getState().showHeadless).toEqual({ [work.instance.id]: true });
    unmount();
  });

  it('lists one a tab holds, asked for or not', async () => {
    const store = useTerminalStore.getState();
    const held = store.openTab(1, 'claude', APP, { chat: true, resume: SCRIPT });
    store.updateTab(held, { phase: 'ready' });
    const { unmount } = render();
    const tree = await list();
    expect(
      await within(tree).findByRole('row', { name: /^每晚的相依套件檢查/ }),
    ).toBeInTheDocument();
    unmount();
  });
});

describe('a list with nothing but conversations that ran headless', () => {
  it('says they are hidden, a click from showing them', async () => {
    const onShow = vi.fn();
    const { user, unmount } = renderWithProviders(
      <ListEmpty query="" hiddenHeadless={3} onShowHeadless={onShow} />,
    );
    expect(await screen.findByRole('status')).toHaveTextContent(
      '這裡只有背景對話（3 段），目前隱藏。',
    );
    await user.click(screen.getByRole('button', { name: '顯示背景對話' }));
    expect(onShow).toHaveBeenCalledOnce();
    unmount();
  });

  it('keeps saying what a search did not find', async () => {
    const { unmount } = renderWithProviders(
      <ListEmpty query="xyz" hiddenHeadless={3} onShowHeadless={() => {}} />,
    );
    expect(await screen.findByRole('status')).toHaveTextContent('xyz');
    expect(screen.queryByRole('button')).toBeNull();
    unmount();
  });
});

describe('the start screen’s recent conversations', () => {
  function seeded() {
    const tab = useTerminalStore.getState().openTab(1, 'claude', APP, { chat: true });
    useHistoryStore.getState().update(tab, () => ({
      ...NO_HISTORY,
      listState: 'ready',
      sessions: [
        {
          id: mockSessionId(10),
          title: 'Call the tool',
          prompt: 'Call',
          updatedAt: 3,
          isHeadless: true,
        },
        { id: mockSessionId(1), title: '登入修正', prompt: '登入', updatedAt: 2 },
      ],
    }));
    return tab;
  }

  it('leave out what ran headless, as the account’s list does', async () => {
    const tab = seeded();
    const { unmount } = renderWithProviders(<RecentSessions tabId={tab} />);
    await screen.findByRole('button', { name: /^登入修正/ });
    expect(screen.queryByRole('button', { name: /Call the tool/ })).toBeNull();
    unmount();
  });

  it('show it, marked, once the account’s list shows those', async () => {
    useSidebarStore.setState({ showHeadless: { [work.instance.id]: true } });
    const tab = seeded();
    const { unmount } = renderWithProviders(<RecentSessions tabId={tab} />);
    const row = await screen.findByRole('button', { name: /^Call the tool/ });
    await waitFor(() => expect(within(row).getByText('背景')).toBeInTheDocument());
    unmount();
  });
});
