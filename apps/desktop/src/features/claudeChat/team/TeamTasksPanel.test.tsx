import { screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { useHistoryStore } from '../history/historyStore';
import { TasksButton } from '../tasks/TasksButton';
import { TasksPanel } from '../tasks/TasksPanel';
import type { BackgroundTask } from '../tasks/taskModel';
import { useTasksPanelStore } from '../tasks/tasksPanelStore';
import { useCardReveal } from './leaderCard';
import { TeamCardsScope } from './teamCardsScope';
import type { TeamRef } from './teamRefs';

vi.mock('../bridgeSession', () => ({ send: vi.fn(), showChatPane: vi.fn() }));
vi.mock('../kit/isShown', () => ({ isShown: () => true }));

const TAB = 'tab';

// The mock daemon's sample tasks: t7k2a works, t9m4c is paused, t3q9b is done.
function ref(job: string, title = job): TeamRef {
  return {
    id: `call-${job}`,
    job,
    input: { account: 'Personal', title, task: `交辦 ${title}` },
    isCleared: false,
  };
}

function seed(refs: readonly TeamRef[], tasks: readonly BackgroundTask[] = []) {
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', tasks, teamJobs: refs } },
  });
}

function render(ui: React.ReactNode) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = vi.spyOn(connection.client, 'call');
  return {
    ...renderWithProviders(<TeamCardsScope>{ui}</TeamCardsScope>, { connection }),
    call,
  };
}

beforeEach(() => {
  useTasksPanelStore.setState({ tabs: {} });
  useHistoryStore.setState({ tabs: {} });
  useCardReveal.setState({ job: null, serial: 0 });
});

describe('tasks for other accounts in the background tasks panel', () => {
  it('count on the button while a helper works, not while paused', async () => {
    seed(
      [ref('t7k2a'), ref('t9m4c'), ref('t3q9b')],
      [{ id: 'agent', state: 'running', isCleared: false } as BackgroundTask],
    );
    render(<TasksButton tabId={TAB} />);
    expect(await screen.findByRole('button', { name: '背景任務，2 個進行中' })).toHaveTextContent(
      '2',
    );
  });

  it('list each with its helper, state and time, paused ones in their own section', async () => {
    seed([ref('t7k2a'), ref('t9m4c'), ref('t3q9b')]);
    useTasksPanelStore.setState({
      tabs: {
        [TAB]: { isOpen: true, isWide: false, isFinishedOpen: true, expanded: [], focus: null },
      },
    });
    const { user, call, unmount } = render(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    await waitFor(() =>
      expect(
        screen.getAllByRole('heading', { level: 4 }).map((heading) => heading.textContent),
      ).toEqual(['進行中1', '已暫停1', '已完成1']),
    );
    const row = screen
      .getByRole('button', { name: /派工給 Personal：修正登入頁的表單驗證/ })
      .closest('li') as HTMLElement;
    expect(within(row).getByRole('img', { name: '進行中' })).toBeInTheDocument();
    expect(within(row).getByText('Personal · claude2')).toBeVisible();
    expect(within(screen.getAllByRole('list')[1] as HTMLElement).getByText('已暫停')).toBeVisible();

    await user.click(within(row).getByRole('button', { name: /派工給 Personal/ }));
    expect(within(row).getByText('協作任務 · Personal · claude2')).toBeInTheDocument();
    expect(within(row).getByText('正在編輯')).toBeInTheDocument();
    await user.click(within(row).getByRole('button', { name: '暫停' }));
    expect(call).toHaveBeenCalledWith('team.pause', { job: 't7k2a' });

    await user.click(within(row).getByRole('button', { name: '在對話中查看' }));
    expect(useCardReveal.getState().job).toBe('t7k2a');

    await user.click(within(row).getByRole('button', { name: '取消任務' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: '取消任務' }));
    expect(call).toHaveBeenCalledWith('team.cancel', { job: 't7k2a' });
    unmount();
  });

  it('clear finished ones with the other finished tasks', async () => {
    seed([ref('t7k2a'), ref('t3q9b')]);
    useTasksPanelStore.setState({
      tabs: {
        [TAB]: { isOpen: true, isWide: false, isFinishedOpen: true, expanded: [], focus: null },
      },
    });
    const { user, unmount } = render(<TasksPanel tabId={TAB} onClosed={() => {}} />);
    await screen.findByRole('button', { name: /整理 API 文件/ });
    await user.click(screen.getByRole('button', { name: '清除已完成' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: /整理 API 文件/ })).toBeNull());
    expect(screen.getByRole('button', { name: /修正登入頁的表單驗證/ })).toBeVisible();
    expect(useChatStore.getState().chats[TAB]?.teamJobs.map((entry) => entry.isCleared)).toEqual([
      false,
      true,
    ]);
    unmount();
  });
});
