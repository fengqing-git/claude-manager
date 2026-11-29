import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '../errors';
import type { DaemonEvent, TeamNotification } from '../types';
import { createInitialState, ids } from './fixtures';
import { createMockConnection } from './index';
import { MockRuntime } from './runtime';
import { mockSessionId } from './scripts/chatHistory';
import { MockTeam } from './team';
import { LOGIN_QUESTION } from './transcripts/loginRun';

async function code(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    return error instanceof DaemonError ? error.apiError.code : 'other';
  }
  return 'none';
}

/** The mock's connection with every `team.notifications` list it sent, latest last. */
async function connect(live = false) {
  const connection = createMockConnection({ live, latency: 0 });
  const lists: TeamNotification[][] = [];
  const jobs: string[] = [];
  connection.client.subscribe((event: DaemonEvent) => {
    if (event.event === 'team.notifications') lists.push(event.data);
    if (event.event === 'team.job') jobs.push(`${event.data.id}:${event.data.conversation ?? ''}`);
  });
  await vi.advanceTimersByTimeAsync(1);
  return { ...connection, lists, jobs };
}

const brief = (list: readonly TeamNotification[]) =>
  list.map(({ job, kind, conversation }) => [job, kind, conversation ?? null]);

beforeEach(() => {
  vi.useFakeTimers({
    toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'],
  });
});

afterEach(() => {
  vi.useRealTimers();
});

describe('the mock’s notifications for conversations', () => {
  it('lists what waited from the start, with each task’s name, helper and conversation', async () => {
    const { client, dispose } = await connect();
    const list = await client.call('team.notifications', null);
    expect(brief(list)).toEqual([
      ['t3q9b', 'message', mockSessionId(4)],
      ['t3q9b', 'finished', mockSessionId(4)],
      // Handed out with no conversation: it waits with nowhere to go.
      ['t9m4c', 'paused', null],
    ]);
    expect(list[0]).toMatchObject({
      id: 1,
      leader: ids.work,
      helper: 'Research',
      title: '整理 API 文件',
      text: expect.stringContaining('staging'),
    });
    dispose();
  });

  it('adopts a task once, for its own leader only, and tells every window', async () => {
    const { client, lists, jobs, dispose } = await connect();
    expect(
      await code(
        client.call('team.adopt', { job: 't9m4c', instance: 'work', conversation: 'a b' }),
      ),
    ).toBe('invalid_request');
    expect(
      await code(
        client.call('team.adopt', { job: 't9m4c', instance: 'Client A', conversation: 'c-1' }),
      ),
    ).toBe('not_found');
    expect(
      await code(
        client.call('team.adopt', { job: 'tzzzz', instance: 'work', conversation: 'c-1' }),
      ),
    ).toBe('not_found');

    const adopted = await client.call('team.adopt', {
      job: 't9m4c',
      instance: 'claude1',
      conversation: 'c-1',
    });
    expect(adopted.conversation).toBe('c-1');
    const again = await client.call('team.adopt', {
      job: 't9m4c',
      instance: ids.work,
      conversation: 'c-2',
    });
    expect(again.conversation).toBe('c-1');
    await vi.advanceTimersByTimeAsync(1);
    expect(jobs).toEqual(['t9m4c:c-1']);
    // Its paused notice now has a conversation to reach.
    expect(brief(lists.at(-1) ?? [])).toContainEqual(['t9m4c', 'paused', 'c-1']);
    expect(lists).toHaveLength(1);
    dispose();
  });

  it('drops what the app delivered or dismissed, and sends the list again', async () => {
    const { client, lists, dispose } = await connect();
    expect(await client.call('team.notified', { ids: [1, 99] })).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(brief(lists.at(-1) ?? [])).toEqual([
      ['t3q9b', 'finished', mockSessionId(4)],
      ['t9m4c', 'paused', null],
    ]);
    await client.call('team.notified', { ids: [99] });
    await vi.advanceTimersByTimeAsync(1);
    expect(lists).toHaveLength(1);
    dispose();
  });

  it('tells a conversation when its task is cancelled or paused, with why', async () => {
    const { client, dispose } = await connect();
    await client.call('team.cancel', { job: 'ta1x7' });
    await client.call('team.pause', { job: 't7k2a' });
    await vi.advanceTimersByTimeAsync(2000);
    const list = await client.call('team.notifications', null);
    expect(brief(list).slice(3)).toEqual([
      ['ta1x7', 'cancelled', mockSessionId(1)],
      ['t7k2a', 'paused', mockSessionId(1)],
    ]);
    expect(list.at(-1)?.text).toMatch(/還沒做完/);
    dispose();
  });

  it('passes on what a running helper writes to the main account, then its report', async () => {
    const { client, lists, dispose } = await connect(true);
    await vi.advanceTimersByTimeAsync(120_000);
    const asked = (lists.at(-1) ?? []).find((notice) => notice.job === 't7k2a');
    expect(asked).toMatchObject({
      kind: 'message',
      text: LOGIN_QUESTION,
      conversation: mockSessionId(1),
    });
    const events = await client.call('team.transcript', { job: 't7k2a', limit: 1000 });
    expect(events.events.map((event) => event.item)).toContainEqual({
      kind: 'message',
      from: 'helper',
      text: LOGIN_QUESTION,
      images: [],
    });
    await vi.advanceTimersByTimeAsync(300_000);
    const ended = (await client.call('team.notifications', null)).filter(
      (notice) => notice.job === 't7k2a',
    );
    expect(ended.map((notice) => notice.kind)).toEqual(['message', 'finished']);
    expect(ended[1]?.text).toMatch(/做了什麼/);
    dispose();
  });

  it('forgets what waited for a task that was deleted', async () => {
    const { client, lists, dispose } = await connect();
    await client.call('team.delete', {
      jobs: ['t3q9b'],
      cancel: false,
      clean: false,
      force: false,
    });
    await vi.advanceTimersByTimeAsync(1);
    expect(brief(lists.at(-1) ?? [])).toEqual([['t9m4c', 'paused', null]]);
    dispose();
  });
});

describe('a task handed out from the mock chat', () => {
  it('belongs to the conversation that adopts it; once its leader learned the state, only the helper’s word waits', async () => {
    const runtime = new MockRuntime(createInitialState(), { live: false, latency: 0 });
    runtime.setConnection('connected');
    const team = new MockTeam(runtime);
    const handlers = team.handlers();
    const tools = team.toolsFor(ids.work);
    const handed = tools.delegate({
      account: 'Personal',
      title: '補上登入表單的錯誤提示',
      task: '補上欄位錯誤提示',
    });
    expect(handed.isError).toBe(false);
    const { job } = JSON.parse(handed.text) as { job: string };
    const session = '7f3c2a10-0000-4000-8000-00000000c0de';
    handlers['team.adopt']({ job, instance: ids.work, conversation: session });

    await vi.advanceTimersByTimeAsync(400_000);
    expect(tools.job(job)?.state).toBe('done');
    const mine = async () =>
      (await handlers['team.notifications'](null)).filter((notice) => notice.job === job);
    expect(brief(await mine())).toEqual([
      [job, 'message', session],
      [job, 'finished', session],
    ]);
    tools.learned(job);
    expect(brief(await mine())).toEqual([[job, 'message', session]]);
    runtime.dispose();
  });
});
