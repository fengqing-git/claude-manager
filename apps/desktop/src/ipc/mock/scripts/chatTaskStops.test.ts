import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '../index';
import { answerTo, event, openChat, parsed } from './chatHarness';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

type Chat = Awaited<ReturnType<typeof openChat>>;
type Message = { type?: string; event?: Record<string, unknown> };

/** A tab whose 背景 turn has started its tasks. */
async function withTasks(prompt = '放到背景'): Promise<Chat> {
  const chat = await openChat(connection);
  chat.send({ type: 'submit', text: prompt });
  await chat.take(100);
  return chat;
}

const isAnswer = (message: Message) => message.event?.kind === 'task_stop';

/** Asks the plugin to stop `task`; its answer after 300 ms, checked against the app's parser. */
async function stop(chat: Chat, requestId: string, task: string) {
  chat.send({ type: 'stop_task', requestId, task });
  expect(((await chat.take(299)) as Message[]).filter(isAnswer)).toEqual([]);
  const [answer, ...rest] = ((await chat.take(1)) as Message[]).filter(isAnswer);
  expect(rest).toEqual([]);
  expect(parsed(answer)).toEqual(answer);
  return answer;
}

const about = (messages: readonly Message[], id: string) =>
  messages.filter(({ event: said }) => said?.task === id || said?.agent === id);

describe('the mock plugin’s TaskStop', () => {
  it('starts a monitor in the 背景 turn too, which the CLI lists among the tasks in flight', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: 'run it in the background' });
    const said = (await chat.take(100)) as Message[];
    expect(said).toContainEqual(
      event({
        kind: 'tool_end',
        id: 'tool-monitor-bg-1',
        isError: false,
        text: 'Monitor started with ID: monitor-bg-1.',
        agent: null,
        task: { id: 'monitor-bg-1', name: '' },
      }),
    );
    const inFlight = said.find(({ event: told }) => told?.kind === 'tasks_inflight');
    expect(inFlight?.event?.tasks).toContainEqual(
      expect.objectContaining({ id: 'monitor-bg-1', type: 'monitor', description: '監看建置' }),
    );
  });

  it('stops a background command: it says it was killed, and its own end never comes', async () => {
    const chat = await withTasks();
    expect(await stop(chat, 's-1', 'shell-bg-1')).toEqual(
      event({
        kind: 'task_stop',
        requestId: 's-1',
        task: 'shell-bg-1',
        ok: true,
        text: 'Successfully stopped task: shell-bg-1 (跑完整測試)',
      }),
    );
    const ended = (await chat.take(100)) as Message[];
    expect(ended).toEqual([
      event({
        kind: 'task_end',
        task: 'shell-bg-1',
        tool: 'tool-shell-bg-1',
        status: 'killed',
        summary: 'Background command "跑完整測試" was stopped',
        result: 'running 42 tests\ntest auth::refresh ... ok\ntest auth::expired ... ok\n',
      }),
    ]);
    expect(parsed(ended[0])).not.toBeNull();
    expect(about((await chat.take(20_000)) as Message[], 'shell-bg-1')).toEqual([]);
  });

  it('stops a background subagent: it ends as aborted, and its later steps never come', async () => {
    const chat = await withTasks();
    expect(await stop(chat, 's-1', 'agent-bg-1')).toMatchObject({
      event: { kind: 'task_stop', ok: true, task: 'agent-bg-1' },
    });
    expect(await chat.take(100)).toEqual([
      event({ kind: 'agent_end', agent: 'agent-bg-1', reason: 'aborted', answer: '' }),
    ]);
    expect(about((await chat.take(20_000)) as Message[], 'agent-bg-1')).toEqual([]);
  });

  it('lets go of the worktree of a subagent it stops', async () => {
    const chat = await withTasks();
    await chat.take(1000);
    const locked = async () =>
      (
        ((await answerTo(chat, { type: 'list_worktrees', detail: false }))?.worktrees ?? []) as {
          isLocked: boolean;
        }[]
      ).filter((row) => row.isLocked);
    expect(await locked()).toHaveLength(1);

    await stop(chat, 's-1', 'agent-tests-1');
    await chat.take(100);
    expect(await locked()).toEqual([]);
  });

  it('cannot stop the monitor: the answer says so, and it keeps running', async () => {
    const chat = await withTasks();
    expect(await stop(chat, 's-1', 'monitor-bg-1')).toEqual(
      event({
        kind: 'task_stop',
        requestId: 's-1',
        task: 'monitor-bg-1',
        ok: false,
        text: 'Task cannot be stopped',
      }),
    );
    expect(await stop(chat, 's-2', 'monitor-bg-1')).toMatchObject({ event: { ok: false } });
  });

  it('says no to a task that is not running', async () => {
    const chat = await withTasks();
    await chat.take(10_000);
    expect(await stop(chat, 's-1', 'shell-bg-1')).toMatchObject({
      event: { kind: 'task_stop', ok: false, task: 'shell-bg-1' },
    });
    expect(await stop(chat, 's-2', 'bash_7')).toMatchObject({ event: { ok: false } });
  });

  it('drops a stop whose fields are out of bounds', async () => {
    const chat = await withTasks();
    for (const command of [
      { requestId: 'S-1', task: 'shell-bg-1' },
      { requestId: 's-1', task: '' },
      { requestId: 's-1', task: 'x'.repeat(257) },
      { requestId: 's-1', task: 'shell-bg-1\n' },
      { requestId: 's-1' },
    ]) {
      chat.send({ type: 'stop_task', ...command });
    }
    const said = (await chat.take(500)) as Message[];
    expect(said.filter(({ event: told }) => told?.kind === 'task_stop')).toEqual([]);
  });
});
