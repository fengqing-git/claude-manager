// The line under a conversation whose turn ended while background tasks still run.
import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from '../ChatTranscript';
import { useChatStore } from '../chatStore';
import { addItems, patchChat, showChat } from '../chatTestKit';
import type { BackgroundTask, TaskState } from './taskModel';
import { useTasksPanelStore } from './tasksPanelStore';

const TAB = 'tab';

const tasks = (...states: TaskState[]) =>
  states.map((state, index) => ({ id: String(index), kind: 'shell', state }) as BackgroundTask);

function Live() {
  const isRunning = useChatStore((state) => state.chats[TAB]?.isRunning === true);
  return (
    <ChatTranscript tabId={TAB} isRunning={isRunning} isAwaiting={false} onShowTerminal={vi.fn()} />
  );
}

async function render() {
  const rendered = renderWithProviders(<Live />, { route: '/chat', path: '/chat' });
  await screen.findByText('Run the tests in the background');
  return rendered;
}

beforeEach(() => {
  showChat(TAB);
  addItems(TAB, { kind: 'user', id: 'u1', text: 'Run the tests in the background', images: [] });
});

afterEach(() => {
  useChatStore.getState().remove(TAB);
  useTasksPanelStore.setState({ tabs: {} });
});

it('says how many it waits for once the turn ended, until the last one did', async () => {
  const { unmount } = await render();
  act(() => patchChat(TAB, { isRunning: true, tasks: tasks('running', 'running') }));
  expect(screen.queryByText(/背景任務/)).not.toBeInTheDocument();
  expect(screen.getByRole('status')).toHaveTextContent('思考中');

  act(() => patchChat(TAB, { isRunning: false }));
  expect(screen.queryByText('思考中')).not.toBeInTheDocument();
  expect(screen.getByText('在等 2 個背景任務')).toBeVisible();
  // Read out as it comes, and shown with the mark of the tab.
  expect(screen.getByRole('status')).toHaveTextContent('在等 2 個背景任務');
  expect(document.querySelector('[data-activity="tasks"]')).not.toBeNull();

  act(() => patchChat(TAB, { tasks: tasks('done', 'running') }));
  expect(screen.getByText('在等 1 個背景任務')).toBeVisible();
  act(() => patchChat(TAB, { tasks: tasks('done', 'failed') }));
  expect(screen.queryByText(/背景任務/)).not.toBeInTheDocument();
  unmount();
});

it('opens the background tasks', async () => {
  const { user, unmount } = await render();
  act(() => patchChat(TAB, { tasks: tasks('running') }));
  await user.click(screen.getByRole('button', { name: '在等 1 個背景任務' }));
  expect(useTasksPanelStore.getState().tabs[TAB]?.isOpen).toBe(true);
  unmount();
});

it('says that the person is waited for when a task asks for something', async () => {
  const { unmount } = await render();
  const attention = { reason: 'permission' as const, message: '' };
  act(() => patchChat(TAB, { tasks: tasks('running'), attention }));
  expect(screen.getByText('等待你的回應')).toBeVisible();
  expect(document.querySelector('[data-activity="waiting"]')).not.toBeNull();
  expect(screen.queryByText(/背景任務/)).not.toBeInTheDocument();
  unmount();
});

it('leaves the line to the CLI’s own work while it compacts', async () => {
  const { unmount } = await render();
  act(() => patchChat(TAB, { tasks: tasks('running'), compactingSince: Date.now() }));
  expect(screen.getByText('正在壓縮對話')).toBeInTheDocument();
  expect(screen.queryByText(/背景任務/)).not.toBeInTheDocument();
  unmount();
});
