import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetChat } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import {
  openChatTab,
  type PlayedBridge,
  playBridge,
  settled,
} from '../worktree/worktreeTestBridge';
import type { BackgroundTask } from './taskModel';
import { canStopTask, openTasksInTerminal, stopTask } from './taskStop';

const terminal = vi.hoisted(() => ({ typed: [] as string[] }));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => '',
  inputTerminal: (_id: string, data: string) => terminal.typed.push(data),
}));
vi.mock('../modelDialog', () => ({ dialogClosed: () => Promise.resolve() }));

let TAB = '';
let bridge: PlayedBridge;

const chat = () => useChatStore.getState().chats[TAB];

async function answerStop(ok: boolean, text = '') {
  await vi.waitFor(() => expect(bridge.sent('stop_task')).toHaveLength(1));
  const [command] = bridge.sent('stop_task');
  bridge.event({ kind: 'task_stop', requestId: command?.requestId, task: command?.task, ok, text });
  await settled();
}

beforeEach(async () => {
  terminal.typed.length = 0;
  TAB = openChatTab({}, '/work/tasks');
  bridge = playBridge(TAB);
  bridge.hello();
  bridge.event({
    kind: 'tool_start',
    id: 'b',
    tool: 'Bash',
    input: { command: 'npm run build', run_in_background: true },
    agent: null,
  });
  bridge.event({
    kind: 'tool_end',
    id: 'b',
    isError: false,
    text: '',
    agent: null,
    task: { id: 'bash_7', name: 'build' },
    worktree: null,
  });
  await settled();
});

afterEach(() => {
  vi.useRealTimers();
  forgetChat(TAB);
});

describe('canStopTask', () => {
  const task = (over: Partial<BackgroundTask>): BackgroundTask =>
    ({ ...chat()?.tasks[0], ...over }) as BackgroundTask;

  it('only offers to stop a running background task the CLI knows by its id', () => {
    expect(canStopTask(task({}))).toBe(true);
    expect(canStopTask(task({ state: 'done' }))).toBe(false);
    expect(canStopTask(task({ isBackground: false }))).toBe(false);
    expect(canStopTask(task({ cliId: null }))).toBe(false);
  });
});

describe('stopTask', () => {
  it('asks the CLI to stop the task by its own id, and it is stopped at once', async () => {
    const stopping = stopTask(TAB, 'b');
    await answerStop(true);
    expect(await stopping).toEqual({ status: 'done' });
    expect(bridge.sent('stop_task')[0]).toMatchObject({ task: 'bash_7' });
    expect(chat()?.tasks[0]).toMatchObject({ state: 'stopped' });
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'task_result', state: 'stopped' });
  });

  it('gives the CLI’s reason when it refuses, cut to 300 characters', async () => {
    const stopping = stopTask(TAB, 'b');
    await answerStop(false, `  ${'Task cannot be stopped '.repeat(20)}`);
    const result = await stopping;
    expect(result.status).toBe('failed');
    expect(result.status === 'failed' && result.reason).toMatch(/^Task cannot be stopped/);
    expect(result.status === 'failed' && result.reason.length).toBeLessThanOrEqual(300);
    expect(chat()?.tasks[0]).toMatchObject({ state: 'running' });
  });

  it('says nobody answered after 10 s', async () => {
    vi.useFakeTimers();
    const stopping = stopTask(TAB, 'b');
    await vi.advanceTimersByTimeAsync(10_000);
    expect(await stopping).toEqual({ status: 'unanswered' });
  });

  it('asks once while a stop of the same task is under way', async () => {
    const first = stopTask(TAB, 'b');
    const second = stopTask(TAB, 'b');
    expect(second).toBe(first);
    await answerStop(true);
    expect(await second).toEqual({ status: 'done' });
    expect(bridge.sent('stop_task')).toHaveLength(1);
  });

  it('asks nothing for a task that cannot be stopped', async () => {
    expect(await stopTask(TAB, 'nope')).toEqual({ status: 'failed', reason: '' });
    expect(bridge.sent('stop_task')).toEqual([]);
  });
});

describe('openTasksInTerminal', () => {
  it('shows the terminal and types `/tasks` into it', async () => {
    await openTasksInTerminal(TAB);
    expect(chat()?.pane).toBe('terminal');
    expect(terminal.typed).toEqual(['\u001b[200~/tasks\u001b[201~', '\r']);
  });
});
