import { act, screen, waitFor, within } from '@testing-library/react';
import { type ReactNode, useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LinkAccountProvider } from '@/features/accounts/browser/webLinks';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { useTasksPanelStore } from '@/features/claudeChat/tasks/tasksPanelStore';
import { markedAsPlugins } from '@/ipc/mock/pluginChats';
import { useInstanceById } from '@/ipc/queries';
import type { CrewTask } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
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

/** The task while its member's program runs. */
const LIVE: CrewTask = {
  ...TASK,
  state: 'working',
  chat: { instance: 'work', session: '0192f7a0-0006-7000-8001-000000000005' },
};

const said = (id: string, text: string): ChatItem => ({ kind: 'user', id, text, images: [] });

/** A command that goes on in the background. */
const running = (id: string, title: string): BackgroundTask => ({
  id,
  kind: 'shell',
  title,
  detail: '',
  command: '',
  state: 'running',
  isBackground: true,
  startedAt: null,
  endedAt: null,
  cliId: id,
  steps: [],
  summary: '',
  result: '',
  isHandedBack: false,
  isCleared: false,
  model: null,
  effort: null,
  branch: null,
});

afterEach(() => {
  useChatStore.setState({ chats: {} });
  useTasksPanelStore.setState({ tabs: {} });
});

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
  const tasks = [running('dev', '開發伺服器')];
  showChat(CHAT, { items: [said('own', '測試放到背景跑')], isRunning: true, tasks });
  renderWithProviders(
    <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
  );
  expect(await screen.findByRole('status')).toHaveTextContent('思考中');
  expect(screen.queryByText(/在等/)).toBeNull();
  act(() => patchChat(CHAT, { isRunning: false }));
  expect(screen.getByRole('status')).toHaveTextContent('在等 1 個背景任務');
  act(() => patchChat(CHAT, { tasks: [] }));
  expect(screen.queryByText(/在等/)).toBeNull();
});

describe('a member’s background tasks', () => {
  const WAITS = '在等 1 個背景任務';
  const panel = () => screen.getByRole('complementary', { name: '背景任務' });

  it('open over its conversation from the line that waits for them, and give the box the keyboard after', async () => {
    const onFocusBox = vi.fn();
    showChat(CHAT, {
      items: [said('own', '測試放到背景跑')],
      tasks: [running('dev', '開發伺服器')],
    });
    const { user } = renderWithProviders(
      <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={onFocusBox} />,
    );
    await user.click(await screen.findByRole('button', { name: WAITS }));
    expect(panel().closest('[inert]')).toBeNull();
    expect(within(panel()).getByText('開發伺服器')).toBeInTheDocument();
    await waitFor(() =>
      expect(within(panel()).getByRole('heading', { name: '背景任務' })).toHaveFocus(),
    );
    // Taking all of the conversation, it leaves none of it to the keyboard behind it.
    const log = screen.getByRole('log');
    expect(log.closest('[inert]')).toBeNull();
    await user.click(within(panel()).getByRole('button', { name: '放大' }));
    expect(log.closest('[inert]')).not.toBeNull();
    await user.keyboard('{Escape}');
    expect(panel().closest('[inert]')).not.toBeNull();
    expect(log.closest('[inert]')).toBeNull();
    expect(onFocusBox).toHaveBeenCalledOnce();
  });

  it('open at the one a row of the conversation started, also once the conversation is over', async () => {
    const start: ChatItem = {
      kind: 'tool',
      id: 'dev',
      tool: 'Bash',
      input: { command: 'pnpm dev', run_in_background: true },
      state: 'done',
      output: '',
      isTask: true,
    };
    showChat(CHAT, {
      items: [said('own', '把開發伺服器放到背景跑'), start],
      tasks: [{ ...running('dev', '開發伺服器'), state: 'stopped' }],
    });
    const { user } = renderWithProviders(
      <TaskChat task={TASK} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />,
    );
    await user.click(await screen.findByRole('button', { name: /^背景指令：開發伺服器/ }));
    expect(panel().closest('[inert]')).toBeNull();
    const row = within(panel()).getByRole('button', { name: /^開發伺服器已停止/ });
    expect(row).toHaveAttribute('aria-expanded', 'true');
    await waitFor(() => expect(row).toHaveFocus());
  });

  it('are closed where the task shows next, and when it is opened again', async () => {
    let showIn: (places: readonly string[]) => void = () => {};
    function Places() {
      const [places, setPlaces] = useState<readonly string[]>(['side']);
      showIn = setPlaces;
      return places.map((place) => (
        <section key={place} aria-label={place}>
          <TaskChat task={LIVE} chatKey={CHAT} onShowTerminal={() => {}} onFocusBox={() => {}} />
        </section>
      ));
    }
    showChat(CHAT, {
      items: [said('own', '測試放到背景跑')],
      tasks: [running('dev', '開發伺服器')],
    });
    const { user } = renderWithProviders(<Places />);
    await user.click(await screen.findByRole('button', { name: WAITS }));
    // Moved to the middle, its copy at the side stays a moment as it was.
    act(() => showIn(['side', 'middle']));
    const middle = screen.getByRole('region', { name: 'middle' });
    expect(within(middle).queryByRole('complementary', { name: '背景任務' })).toBeNull();
    act(() => showIn(['middle']));
    expect(panel().closest('[inert]')).not.toBeNull();
    await user.click(within(middle).getByRole('button', { name: WAITS }));
    expect(panel().closest('[inert]')).toBeNull();
    act(() => showIn([]));
    act(() => showIn(['side']));
    expect(panel().closest('[inert]')).not.toBeNull();
  });
});

describe('a file a member names', () => {
  const ACCOUNT = sampleInstance('work').instance.id;
  const FOLDER = '/Users/me/Developer/app';
  const WORKTREE = `${FOLDER}/.claude/worktrees/cm-t00001`;

  /** Drawn once the account is known: a file opens on its behalf. */
  function Known({ children }: { children: ReactNode }) {
    return useInstanceById(ACCOUNT) ? children : null;
  }

  it.each([
    ['its own work folder', { ...LIVE, worktree: WORKTREE }, WORKTREE],
    ['the goal’s folder without one', LIVE, FOLDER],
  ])('opens from %s, as its account sees it', async (_name, task, from) => {
    showChat(CHAT, {
      items: [{ kind: 'assistant', id: 'a1', text: '改了 `src/login.ts:42`。' }],
    });
    const { user, connection } = renderWithProviders(
      <LinkAccountProvider value={ACCOUNT}>
        <Known>
          <TaskChat
            task={task}
            folder={FOLDER}
            chatKey={CHAT}
            onShowTerminal={() => {}}
            onFocusBox={() => {}}
          />
        </Known>
      </LinkAccountProvider>,
    );
    const openInEditor = vi.spyOn(connection.host, 'openInEditor').mockResolvedValue();
    await user.click(await screen.findByRole('button', { name: /login\.ts/ }));
    expect(openInEditor.mock.calls).toEqual([[ACCOUNT, `${from}/src/login.ts`, 42]]);
  });
});
