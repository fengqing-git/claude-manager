import { act, screen, within } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { markedAsPlugins } from '@/ipc/mock/pluginChats';
import type { CrewTask } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TaskChat } from './TaskChat';

const CHAT = 'crew-task-chat';

const TASK: CrewTask = {
  id: 't00001',
  goal: 'o1role',
  project: 'g1cmdv',
  title: '登入頁',
  member: 'm00001',
  memberName: '前端',
  worker: { account: 'work' },
  workerName: 'Work',
  state: 'done',
  next: 'member',
  workspace: 'own',
  input: { isLive: false, canContinue: true },
  createdAt: '2026-11-17T08:00:00Z',
  since: '2026-11-17T08:00:00Z',
};

const said = (id: string, text: string): ChatItem => ({ kind: 'user', id, text, images: [] });

afterEach(() => useChatStore.setState({ chats: {} }));

it('draws a member’s conversation as before: 駕駛員’s words, a plugin’s, and the person’s', async () => {
  showChat(CHAT, {
    items: [
      said('brief', '登入頁改版。做完跑測試並回報。'),
      { kind: 'assistant', id: 'a1', text: '好，我先看現有的登入頁。' },
      said('pilot', '[Message from your pilot (駕駛員)]\n\n先跑測試'),
      said('plugin', markedAsPlugins({ id: 'p1', slug: 'tidy', name: 'Tidy' }, '記得更新文件')),
      said('own', '我自己補一句'),
    ],
  });
  renderWithProviders(
    <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
  );
  const row = (id: string) => {
    const found = document.querySelector<HTMLElement>(`[data-item-id="${id}"]`);
    if (!found) throw new Error(`no row ${id}`);
    return found;
  };
  expect(await screen.findByText('登入頁改版。做完跑測試並回報。')).toBeInTheDocument();
  expect(row('brief')).toHaveAttribute('data-from', 'leader');
  expect(row('pilot')).toHaveAttribute('data-from', 'leader');
  expect(within(row('pilot')).getByText('先跑測試')).toBeInTheDocument();
  expect(row('plugin')).toHaveAttribute('data-from', 'plugin');
  expect(within(row('plugin')).getByText('插件「Tidy」')).toBeInTheDocument();
  expect(within(row('plugin')).getByText('記得更新文件')).toBeInTheDocument();
  expect(row('own')).not.toHaveAttribute('data-from');
  expect(screen.queryByText(/Message from plugin/)).toBeNull();
});

it('says how many background tasks a member who finished its turn waits for', async () => {
  const chat = { instance: 'work', session: '0192f7a0-0006-7000-8001-000000000005' };
  const tasks = [{ id: 'dev', kind: 'shell', state: 'running' } as BackgroundTask];
  showChat(CHAT, { items: [said('own', '測試放到背景跑')], isRunning: true, tasks });
  renderWithProviders(
    <TaskChat
      task={{ ...TASK, state: 'working', chat }}
      chatKey={CHAT}
      onShowTerminal={() => {}}
      onFocusBox={() => {}}
    />,
  );
  expect(await screen.findByRole('status')).toHaveTextContent('思考中');
  expect(screen.queryByText(/在等/)).toBeNull();
  act(() => patchChat(CHAT, { isRunning: false }));
  expect(screen.getByRole('status')).toHaveTextContent('在等 1 個背景任務');
  // No panel of them opens here, so there is nothing to press.
  expect(screen.queryByRole('button', { name: /背景任務/ })).toBeNull();
  act(() => patchChat(CHAT, { tasks: [] }));
  expect(screen.queryByText(/在等/)).toBeNull();
});
