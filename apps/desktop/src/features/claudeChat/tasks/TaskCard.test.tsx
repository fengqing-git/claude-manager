import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { TaskCard } from './TaskCard';
import type { BackgroundTask } from './taskModel';
import { openTasksInTerminal, type StopResult, stopTask } from './taskStop';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));
vi.mock('./taskStop', async (original) => ({
  ...(await original<typeof import('./taskStop')>()),
  stopTask: vi.fn(),
  openTasksInTerminal: vi.fn(async () => {}),
}));

const TAB = 'tab';
const BRANCH = 'worktree-agent-a1b2';

function task(over: Partial<BackgroundTask> = {}): BackgroundTask {
  return {
    id: 'a',
    kind: 'agent',
    title: '整理測試',
    detail: 'Explore',
    command: '',
    state: 'done',
    isBackground: true,
    startedAt: 1000,
    endedAt: 13_000,
    cliId: 'a',
    steps: [],
    summary: '',
    result: '',
    isHandedBack: false,
    isCleared: false,
    model: null,
    effort: null,
    branch: null,
    ...over,
  };
}

function card(shown: BackgroundTask, isExpanded: boolean) {
  return renderWithProviders(
    <ul>
      <TaskCard
        tabId={TAB}
        task={shown}
        now={13_000}
        isExpanded={isExpanded}
        focusSerial={null}
        onToggle={() => {}}
      />
    </ul>,
  );
}

beforeEach(() => {
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active' } } });
});

afterEach(() => {
  toastQueue.clear();
  vi.mocked(stopTask).mockReset();
  vi.mocked(openTasksInTerminal).mockClear();
});

describe('a subagent working in its own worktree', () => {
  it('carries its branch on its row, after the title and ahead of what it runs on', async () => {
    card(task({ branch: BRANCH, model: 'claude-opus-5-5', effort: 'high' }), false);
    const head = await screen.findByRole('button', { name: /整理測試/ });
    expect(head).toHaveAccessibleName(
      /^整理測試\s*分支 worktree-agent-a1b2\s*模型：Opus 5\.5，思考強度：High\s*12s$/,
    );
    const shown = within(head).getByText(BRANCH);
    expect(shown).toHaveAttribute('aria-hidden', 'true');
    // Dropped from the row where the panel is narrow; the facts below always have it.
    expect(shown.parentElement).toHaveClass('branchLine');
    expect(shown.parentElement).toHaveAttribute('title', BRANCH);
  });

  it('names the branch among the facts of the open task', async () => {
    card(task({ branch: BRANCH }), true);
    const facts = (await screen.findByText(/子代理 · Explore · 在背景執行/)) as HTMLElement;
    const fact = facts.querySelector('.branchFact') as HTMLElement;
    expect(within(fact).getByText(BRANCH)).toHaveAttribute('aria-hidden', 'true');
    expect(within(fact).getByText(`分支 ${BRANCH}`)).toHaveClass('visually-hidden');
    expect(fact.querySelector('.lucide-git-branch')).not.toBeNull();
  });

  it('draws nothing of the kind for a subagent in the session’s folder', async () => {
    card(task(), true);
    const facts = await screen.findByText('子代理 · Explore · 在背景執行');
    expect(facts.querySelector('.branchFact')).toBeNull();
    expect(
      screen.getByRole('button', { name: /整理測試/ }).querySelector('.branchLine'),
    ).toBeNull();
  });
});

const RUNNING = { state: 'running', endedAt: null, isBackground: true, cliId: 'bash_7' } as const;

/** The card as the panel draws it: from the store, so a test can settle the task. */
function LiveCard() {
  const shown = useChatStore((state) => state.chats[TAB]?.tasks[0]);
  return shown ? (
    <ul>
      <TaskCard
        tabId={TAB}
        task={shown}
        now={13_000}
        isExpanded={false}
        focusSerial={null}
        onToggle={() => {}}
      />
    </ul>
  ) : null;
}

function seedLive(over: Partial<BackgroundTask>) {
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', tasks: [task(over)] } },
  });
  return renderWithProviders(<LiveCard />);
}

function settle(state: BackgroundTask['state']) {
  act(() => {
    useChatStore.setState((store) => {
      const chat = store.chats[TAB] ?? INITIAL_CHAT;
      return {
        chats: {
          [TAB]: { ...chat, tasks: chat.tasks.map((one) => ({ ...one, state, endedAt: 14_000 })) },
        },
      };
    });
  });
}

/** A stop the test answers when it likes. */
function heldStop() {
  let answer: (result: StopResult) => void = () => {};
  vi.mocked(stopTask).mockImplementation(
    () =>
      new Promise<StopResult>((resolve) => {
        answer = resolve;
      }),
  );
  return (result: StopResult) => act(async () => answer(result));
}

describe('stopping a background task', () => {
  it('offers a stop only for what runs in the background and the CLI knows by its id', async () => {
    const { unmount } = card(task({ ...RUNNING, kind: 'shell', title: 'npm test' }), false);
    const stop = await screen.findByRole('button', { name: '停止「npm test」' });
    // Beside the line, never inside it: pressing it must not open the task.
    expect(screen.getByRole('button', { name: /^進行中npm test/ })).not.toContainElement(stop);
    unmount();

    for (const over of [
      { state: 'done' },
      { ...RUNNING, cliId: null },
      { ...RUNNING, isBackground: false },
    ] as const) {
      const shown = card(task({ ...over, kind: 'shell', title: 'npm test' }), false);
      await screen.findByRole('button', { name: /npm test/ });
      expect(screen.queryByRole('button', { name: /^停止/ })).toBeNull();
      shown.unmount();
    }
  });

  it('asks the CLI at once, waits with a spinner, and goes when the task has stopped', async () => {
    const answer = heldStop();
    const { user } = seedLive({ ...RUNNING, kind: 'shell', title: 'npm test' });
    await user.click(await screen.findByRole('button', { name: '停止「npm test」' }));
    expect(stopTask).toHaveBeenCalledWith(TAB, 'a');
    const waiting = screen.getByRole('button', { name: '正在停止…' });
    expect(waiting).toHaveAttribute('data-pending', 'true');
    expect(waiting.querySelector('[class*="spinner"]')).not.toBeNull();
    // Pressing again while it waits asks nothing more.
    await user.click(waiting);
    expect(stopTask).toHaveBeenCalledTimes(1);

    settle('stopped');
    await answer({ status: 'done' });
    expect(screen.queryByRole('button', { name: /^停止|正在停止/ })).toBeNull();
    expect(screen.getByText('已停止')).toBeInTheDocument();
    expect(screen.queryByText('無法停止這個任務')).toBeNull();
  });

  it('says why when the CLI refuses, and offers /tasks in the terminal', async () => {
    const answer = heldStop();
    const { user } = seedLive({ ...RUNNING, kind: 'monitor', title: '監看建置' });
    await user.click(await screen.findByRole('button', { name: '停止「監看建置」' }));
    await answer({ status: 'failed', reason: 'Task cannot be stopped' });

    expect(await screen.findByText('無法停止這個任務')).toBeInTheDocument();
    expect(screen.getByText('Task cannot be stopped')).toBeInTheDocument();
    // The task runs on, and can be asked again.
    expect(screen.getByRole('button', { name: '停止「監看建置」' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '到終端機' }));
    expect(openTasksInTerminal).toHaveBeenCalledWith(TAB);
  });

  it('points to the terminal when the CLI says nothing at all', async () => {
    const answer = heldStop();
    const { user } = seedLive({ ...RUNNING, kind: 'shell', title: 'npm test' });
    await user.click(await screen.findByRole('button', { name: '停止「npm test」' }));
    await answer({ status: 'unanswered' });
    expect(await screen.findByText('無法停止這個任務')).toBeInTheDocument();
    expect(screen.getByText('可以到終端機用 /tasks 停止它。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '到終端機' })).toBeInTheDocument();
  });

  it('cuts a long refusal short', async () => {
    const answer = heldStop();
    const { user } = seedLive({ ...RUNNING, kind: 'shell', title: 'npm test' });
    await user.click(await screen.findByRole('button', { name: '停止「npm test」' }));
    await answer({ status: 'failed', reason: `${'x'.repeat(400)}` });
    expect(await screen.findByText('x'.repeat(300))).toBeInTheDocument();
  });

  it('keeps showing a stop under way when the row is drawn again', async () => {
    const answer = heldStop();
    const first = seedLive({ ...RUNNING, kind: 'shell', title: 'npm test' });
    await first.user.click(await screen.findByRole('button', { name: '停止「npm test」' }));
    first.unmount();

    renderWithProviders(<LiveCard />);
    expect(await screen.findByRole('button', { name: '正在停止…' })).toBeInTheDocument();
    await answer({ status: 'unanswered' });
    // One toast for one stop, however many rows waited on it.
    expect(await screen.findAllByText('無法停止這個任務')).toHaveLength(1);
    expect(screen.getByRole('button', { name: '停止「npm test」' })).toBeInTheDocument();
  });
});

describe('a running subagent’s row', () => {
  const reading = {
    id: 's1',
    tool: 'Read',
    input: { file_path: '/src/parse.rs' },
    state: 'running' as const,
    output: '',
  };

  it('says what it does now under its title while it is shut, and not once it is open', async () => {
    const running = task({ state: 'running', endedAt: null, steps: [reading] });
    const { unmount } = card(running, false);
    const head = await screen.findByRole('button', { name: /^(進行中\s*)?整理測試/ });
    expect(within(head).getByText(/parse\.rs/)).toBeVisible();
    unmount();
    card(running, true);
    const open = await screen.findByRole('button', { name: /^(進行中\s*)?整理測試/ });
    expect(within(open).queryByText(/parse\.rs/)).toBeNull();
  });

  it('says nothing more once it ended, or for a command', async () => {
    const { unmount } = card(task({ steps: [reading] }), false);
    const head = await screen.findByRole('button', { name: /^(進行中\s*)?整理測試/ });
    expect(within(head).queryByText(/parse\.rs/)).toBeNull();
    unmount();
    card(task({ kind: 'shell', state: 'running', endedAt: null, steps: [reading] }), false);
    const shell = await screen.findByRole('button', { name: /^(進行中\s*)?整理測試/ });
    expect(within(shell).queryByText(/parse\.rs/)).toBeNull();
  });

  it('started by another subagent, is drawn in under it and says so', async () => {
    const parent = task({ id: 'p', title: '規劃', cliId: 'a0' });
    renderWithProviders(
      <ul>
        <TaskCard
          tabId={TAB}
          task={task({ parent: 'a0' })}
          now={13_000}
          isExpanded={false}
          focusSerial={null}
          onToggle={() => {}}
          depth={1}
          parent={parent}
        />
      </ul>,
    );
    const head = await screen.findByRole('button', { name: /^(進行中\s*)?整理測試/ });
    expect(head).toHaveAccessibleName(/由「規劃」啟動/);
    expect(head.closest('li')).toHaveAttribute('data-nested', 'true');
  });
});
