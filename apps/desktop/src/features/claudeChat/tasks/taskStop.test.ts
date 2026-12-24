import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { addItems, patchChat, showChat } from '../chatTestKit';
import type { BackgroundTask } from './taskModel';
import { canStopTask, openTasksInTerminal, stopTask } from './taskStop';

const mocks = vi.hoisted(() => ({
  stopTask: vi.fn(),
  showChatPane: vi.fn(),
  sendMessage: vi.fn(async () => true),
}));

vi.mock('../viewer/daemonChat', () => ({ stopTask: mocks.stopTask }));
vi.mock('../chatActions', () => ({ showChatPane: mocks.showChatPane }));
vi.mock('../composerSend', () => ({ sendMessage: mocks.sendMessage }));

const TAB = 'tab';

const BUILD = {
  id: 'b',
  kind: 'shell',
  title: 'npm run build',
  detail: '',
  command: 'npm run build',
  state: 'running',
  isBackground: true,
  cliId: 'bash_7',
} as unknown as BackgroundTask;

/** The conversation as it stands in this window's tab, with something said in it. */
function stands(tab: Pick<TerminalTab, 'phase' | 'held'>): void {
  addItems(TAB, { kind: 'user', id: 'user-1', text: 'build it', images: [] });
  useTerminalStore.setState({
    tabs: {
      [TAB]: {
        id: TAB,
        slot: 1,
        kind: 'claude',
        cwd: '/work',
        chat: true,
        title: 'app',
        exitCode: null,
        endedByStop: false,
        error: null,
        ...tab,
      },
    },
  });
}

/** Over in this window; in the first, it goes on in another, and would take what is sent. */
const OVER = [
  ['another window took it over', { phase: 'exited', held: { kind: 'takenOver' } }],
  ['its session ended', { phase: 'exited' }],
] as const;

beforeEach(() => {
  vi.clearAllMocks();
  showChat(TAB);
  patchChat(TAB, { tasks: [BUILD] });
});
afterEach(() => useTerminalStore.setState({ tabs: {} }));

describe('canStopTask', () => {
  const task = (over: Partial<BackgroundTask>) => ({ ...BUILD, ...over }) as BackgroundTask;

  it('only offers to stop a running background task the CLI knows by its id', () => {
    expect(canStopTask(task({}))).toBe(true);
    expect(canStopTask(task({ state: 'done' }))).toBe(false);
    expect(canStopTask(task({ isBackground: false }))).toBe(false);
    expect(canStopTask(task({ cliId: null }))).toBe(false);
  });
});

describe('stopTask', () => {
  it('asks the daemon to stop the task by its id in the panel, not the CLI’s own', async () => {
    mocks.stopTask.mockResolvedValue({ status: 'done' });
    expect(await stopTask(TAB, 'b')).toEqual({ status: 'done' });
    expect(mocks.stopTask).toHaveBeenCalledWith(TAB, 'b');
  });

  it('asks once while a stop of the same task is under way', async () => {
    let answer: (value: unknown) => void = () => {};
    mocks.stopTask.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );
    const first = stopTask(TAB, 'b');
    const second = stopTask(TAB, 'b');
    expect(second).toBe(first);
    answer({ status: 'done' });
    expect(await second).toEqual({ status: 'done' });
    expect(mocks.stopTask).toHaveBeenCalledTimes(1);
  });

  it('asks nothing for a task that cannot be stopped', async () => {
    expect(await stopTask(TAB, 'nope')).toEqual({ status: 'failed', reason: '' });
    expect(mocks.stopTask).not.toHaveBeenCalled();
  });

  it.each(OVER)('asks nothing of a conversation once %s', async (_name, tab) => {
    mocks.stopTask.mockResolvedValue({ status: 'done' });
    stands(tab);
    expect(await stopTask(TAB, 'b')).toEqual({ status: 'failed', reason: '' });
    expect(mocks.stopTask).not.toHaveBeenCalled();

    stands({ phase: 'ready' });
    expect(await stopTask(TAB, 'b')).toEqual({ status: 'done' });
  });
});

describe('openTasksInTerminal', () => {
  it('shows the terminal and sends `/tasks` there', async () => {
    await openTasksInTerminal(TAB);
    expect(mocks.showChatPane).toHaveBeenCalledWith(TAB, 'terminal');
    expect(mocks.sendMessage).toHaveBeenCalledWith(TAB, '/tasks', []);
  });

  it.each(OVER)('types nothing into a conversation once %s', async (_name, tab) => {
    stands(tab);
    await openTasksInTerminal(TAB);
    expect(mocks.showChatPane).not.toHaveBeenCalled();
    expect(mocks.sendMessage).not.toHaveBeenCalled();

    stands({ phase: 'ready' });
    await openTasksInTerminal(TAB);
    expect(mocks.sendMessage).toHaveBeenCalledWith(TAB, '/tasks', []);
  });
});
