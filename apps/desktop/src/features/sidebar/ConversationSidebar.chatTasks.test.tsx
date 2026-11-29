import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { useTasksPanelStore } from '@/features/claudeChat/tasks/tasksPanelStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const APP = '/Users/me/Developer/app';
const SPEED = '0192f7a0-0006-7000-8001-000000000005';
const work = sampleInstance('work');

function task(id: string, title: string, over: Partial<BackgroundTask> = {}): BackgroundTask {
  return {
    id,
    kind: 'agent',
    title,
    detail: 'Explore',
    command: '',
    state: 'running',
    isBackground: true,
    startedAt: Date.now() - 30_000,
    endedAt: null,
    cliId: `cli-${id}`,
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: 'claude-haiku-5',
    effort: null,
    branch: null,
    ...over,
  };
}

afterEach(() => {
  setUiPreferences({ conversationsCollapsed: false, conversationsWidth: null });
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  useTasksPanelStore.setState({ tabs: {} });
  useTerminalStore.getState().closeAll();
  toastQueue.clear();
});

describe('what a conversation runs on the side, in the sidebar', () => {
  it('lists its running subagents under it, nested, and opens one in its tasks panel', async () => {
    const store = useTerminalStore.getState();
    const tab = store.openTab(1, 'claude', APP, { chat: true, resume: SPEED });
    store.updateTab(tab, { phase: 'ready' });
    const tasks = [
      task('c1', '規劃重構'),
      task('c2', '讀解析器', { parent: 'cli-c1' }),
      task('c3', '已完成的', { state: 'done', endedAt: Date.now() }),
    ];
    useChatStore.setState({
      chats: { [tab]: { ...INITIAL_CHAT, phase: 'active', sessionId: SPEED, tasks } },
    });
    const { user, unmount } = renderWithProviders(<TerminalArea view={work} />, {
      connection: createMockConnection({ live: false, latency: 0, sampleConversations: true }),
    });
    const tree = await screen.findByRole('treegrid', { name: '對話列表' });
    const parent = await within(tree).findByRole('row', { name: /^子代理「規劃重構」/ });
    const child = within(tree).getByRole('row', { name: /^子代理「讀解析器」/ });
    expect(child).toHaveAccessibleName(/由「規劃重構」啟動$/);
    expect(Number(child.getAttribute('aria-level'))).toBe(
      Number(parent.getAttribute('aria-level')) + 1,
    );
    expect(within(tree).queryByRole('row', { name: /已完成的/ })).toBeNull();

    await user.click(within(child).getByText('讀解析器'));
    await waitFor(() =>
      expect(useTasksPanelStore.getState().tabs[tab]).toMatchObject({
        isOpen: true,
        focus: { id: 'c2' },
      }),
    );
    expect(useTerminalStore.getState().active[1]).toBe(tab);

    act(() => {
      useChatStore.setState((state) => {
        const chat = state.chats[tab];
        if (!chat) return state;
        const ended = chat.tasks.map((each) => ({ ...each, state: 'done' as const }));
        return { chats: { ...state.chats, [tab]: { ...chat, tasks: ended } } };
      });
    });
    await waitFor(() =>
      expect(within(tree).queryByRole('row', { name: /^子代理「規劃重構」/ })).toBeNull(),
    );
    unmount();
  });
});
