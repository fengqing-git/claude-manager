import { screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { showChatPane } from '../chatActions';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { type TaskResultItem, TaskResultRow } from './TaskResultRow';
import type { BackgroundTask } from './taskModel';
import { useTasksPanelStore } from './tasksPanelStore';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));
vi.mock('./taskStop', () => ({
  canStopTask: vi.fn(() => false),
  stopTask: vi.fn(),
  openTasksInTerminal: vi.fn(),
}));

const TAB = 'tab';

function result(over: Partial<TaskResultItem> = {}): TaskResultItem {
  return {
    kind: 'task_result',
    id: 'r1',
    taskId: 'call-1',
    taskKind: 'shell',
    title: 'npm test',
    state: 'done',
    summary: 'Background command "npm test" completed (exit code 0)',
    durationMs: 4200,
    ...over,
  };
}

const LISTED = { id: 'call-1' } as BackgroundTask;

beforeEach(() => {
  useTasksPanelStore.setState({ tabs: {} });
  const chat = { ...INITIAL_CHAT, phase: 'active' as const, tasks: [LISTED] };
  useChatStore.setState({ chats: { [TAB]: chat } });
  vi.mocked(showChatPane).mockClear();
});

describe('TaskResultRow', () => {
  it('says that a task finished, with its exit code and how long it ran', async () => {
    renderWithProviders(<TaskResultRow tabId={TAB} item={result()} />);
    const row = await screen.findByRole('button');
    expect(row).toHaveAccessibleName(
      /^背景指令「npm test」已完成\s*結束代碼 0\s*4s\s*在背景任務面板中查看$/,
    );
    expect(row.querySelector('.lucide-check')).not.toBeNull();
    expect(row).toHaveAttribute('data-item-id', 'r1');
  });

  it('says that a task failed, in words and not by color alone', async () => {
    renderWithProviders(
      <TaskResultRow
        tabId={TAB}
        item={result({
          taskKind: 'agent',
          title: '整理測試',
          state: 'failed',
          summary: '',
          durationMs: 72_000,
        })}
      />,
    );
    const row = await screen.findByRole('button');
    expect(row).toHaveAccessibleName(/^子代理「整理測試」失敗\s*1m 12s/);
    expect(row).toHaveAttribute('data-state', 'failed');
    expect(row.querySelector('.lucide-circle-alert')).not.toBeNull();
    expect(row).not.toHaveTextContent('結束代碼');
  });

  it('says that a task was stopped, and leaves out the time when it is not known', async () => {
    renderWithProviders(
      <TaskResultRow
        tabId={TAB}
        item={result({
          taskKind: 'monitor',
          title: '監看建置',
          state: 'stopped',
          summary: '',
          durationMs: null,
        })}
      />,
    );
    const row = await screen.findByRole('button');
    expect(row).toHaveAccessibleName(/^監看「監看建置」已停止\s*在背景任務面板中查看$/);
    expect(row.querySelector('.lucide-square')).not.toBeNull();
  });

  it('keeps the title apart, so a long one gives way and can still be read in full', async () => {
    const title = '把整個專案的測試都跑一遍，然後整理出失敗的項目和它們的原因';
    renderWithProviders(<TaskResultRow tabId={TAB} item={result({ title })} />);
    const shown = await screen.findByText(title);
    expect(shown).toHaveClass('title');
    expect(shown).toHaveAttribute('title', title);
    expect(shown.previousElementSibling).toHaveTextContent(/^背景指令「$/);
    expect(shown.nextElementSibling).toHaveTextContent(/^」已完成$/);
  });

  it('names an untitled task as the panel does', async () => {
    renderWithProviders(<TaskResultRow tabId={TAB} item={result({ title: '' })} />);
    expect(await screen.findByRole('button')).toHaveAccessibleName(
      /^背景指令「未命名的任務」已完成/,
    );
  });

  it('reads in English too', async () => {
    renderWithProviders(<TaskResultRow tabId={TAB} item={result({ state: 'stopped' })} />, {
      language: 'en',
    });
    expect(await screen.findByRole('button')).toHaveAccessibleName(
      /^Background command “npm test” stopped/,
    );
  });

  it('is no button where the panel has no such task to open', async () => {
    renderWithProviders(<TaskResultRow tabId={TAB} item={result({ taskId: 'call-2' })} />);
    const row = (await screen.findByText('npm test')).closest('[data-item-id]');
    expect(row).toHaveTextContent(/^背景指令「npm test」已完成結束代碼 04s$/);
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('takes the exit code that a command left with over the CLI’s line', async () => {
    const item = result({ state: 'failed', summary: 'MCP task k1 completed.', exitCode: 101 });
    renderWithProviders(<TaskResultRow tabId={TAB} item={item} />);
    expect(await screen.findByRole('button')).toHaveTextContent('結束代碼 101');
  });

  it('opens the tasks panel at that task', async () => {
    const { user } = renderWithProviders(<TaskResultRow tabId={TAB} item={result()} />);
    await user.click(await screen.findByRole('button'));
    expect(showChatPane).toHaveBeenCalledWith(TAB, 'chat');
    const panel = useTasksPanelStore.getState().tabs[TAB];
    expect(panel?.isOpen).toBe(true);
    expect(panel?.expanded).toEqual(['call-1']);
    expect(panel?.focus?.id).toBe('call-1');
  });
});
