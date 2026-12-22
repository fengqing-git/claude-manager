import { beforeEach, describe, expect, it, vi } from 'vitest';
import { patchChat, showChat } from '../chatTestKit';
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

beforeEach(() => {
  vi.clearAllMocks();
  showChat(TAB);
  patchChat(TAB, { tasks: [BUILD] });
});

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
});

describe('openTasksInTerminal', () => {
  it('shows the terminal and sends `/tasks` there', async () => {
    await openTasksInTerminal(TAB);
    expect(mocks.showChatPane).toHaveBeenCalledWith(TAB, 'terminal');
    expect(mocks.sendMessage).toHaveBeenCalledWith(TAB, '/tasks', []);
  });
});
