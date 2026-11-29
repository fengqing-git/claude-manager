import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '../index';
import { openChat, parsed } from './chatHarness';
import { costOf, usageOf } from './chatNumbers';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

type Message = { type?: string; event?: Record<string, unknown> };
type Chat = Awaited<ReturnType<typeof openChat>>;

/** The turn ends among `messages`, each checked to read back whole with the app's own parser. */
function endsOf(messages: readonly unknown[]): Record<string, unknown>[] {
  return (messages as Message[]).flatMap((message) => {
    if (message.event?.kind !== 'turn_end') return [];
    expect(parsed(message)).toEqual(message);
    return [message.event];
  });
}

const usageReadings = (messages: readonly unknown[]) =>
  (messages as Message[]).filter((message) => message.event?.kind === 'usage');

describe('the numbers of a mock turn', () => {
  it('ends the default turn with its time, the tokens its five calls used and their cost', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    await chat.take(1000);
    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    const usage = { input: 4530, output: 1840, cacheRead: 45_000, cacheWrite: 5500 };
    expect(endsOf(await chat.take(1000))).toEqual([
      {
        kind: 'turn_end',
        turn: 'mock-turn-1',
        reason: 'answer',
        detail: '',
        durationMs: 1690,
        usage,
        costUsd: 0.125525,
      },
    ]);
    expect(costOf(usage)).toBe(0.125525);
  });

  it('counts a short answer that cost under a cent, and the slow turn’s twelve seconds', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '問我一個問題' });
    await chat.take(2000);
    chat.send({ type: 'answer', id: '1', decision: 'allow', answers: {} });
    const [short] = endsOf(await chat.take(100));
    expect(short).toMatchObject({
      durationMs: 2000,
      usage: { input: 30, output: 44, cacheRead: 0, cacheWrite: 0 },
      costUsd: 0.00125,
    });

    chat.send({ type: 'submit', text: 'slow' });
    const [slow] = endsOf(await chat.take(12_000));
    expect(slow).toMatchObject({ durationMs: 12_000, usage: { output: 480 } });
  });

  it('gives a failed or stopped turn its duration only', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '錯誤' });
    chat.send({ type: 'submit', text: 'slow' });
    const [failed] = endsOf(await chat.take(3000));
    chat.send({ type: 'abort' });
    const [stopped] = endsOf(await chat.take(100));
    expect(failed).toEqual({
      kind: 'turn_end',
      turn: 'mock-turn-1',
      reason: 'error',
      detail: 'API Error: 529 overloaded',
      durationMs: 0,
    });
    expect(stopped).toEqual({
      kind: 'turn_end',
      turn: 'mock-turn-2',
      reason: 'aborted',
      detail: '',
      durationMs: 3000,
    });
  });

  it('carries numbers on every scripted turn’s end', async () => {
    const chat = await openChat(connection);
    for (const prompt of ['工具', '排版', '放到背景', '尋找', '進入 worktree', '計畫']) {
      chat.send({ type: 'submit', text: prompt });
      const ends = endsOf(await chat.take(10_000));
      expect(ends, prompt).toHaveLength(prompt === '計畫' ? 0 : 1);
      for (const end of ends) {
        expect(end, prompt).toMatchObject({
          durationMs: expect.any(Number),
          costUsd: expect.any(Number),
        });
        expect(Object.keys(end.usage as object), prompt).toEqual([
          'input',
          'output',
          'cacheRead',
          'cacheWrite',
        ]);
      }
    }
  });

  it('reads usage without a rate-limit window while the account is billed by usage', async () => {
    const chat: Chat = await openChat(connection);
    chat.send({ type: 'usage' });
    const [subscribed] = usageReadings(await chat.take());
    expect(subscribed?.event?.rateLimits).toHaveLength(2);

    connection.scenarios.billedByUsage(true);
    const [again] = usageReadings(await chat.take());
    expect(again?.event?.rateLimits).toEqual([]);
    expect(parsed(again)).toMatchObject({ event: { usage: { rateLimits: [], costUsd: 0.42 } } });
    chat.send({ type: 'usage' });
    expect(usageReadings(await chat.take())[0]?.event?.rateLimits).toEqual([]);

    connection.scenarios.billedByUsage(false);
    expect(usageReadings(await chat.take())[0]?.event).toEqual(subscribed?.event);
  });

  it('counts output as the larger of what the status line said and what the turn wrote', () => {
    expect(usageOf(0, 0, 0)).toEqual({ input: 30, output: 40, cacheRead: 0, cacheWrite: 0 });
    expect(usageOf(2, 100, 0).output).toBe(340);
    expect(usageOf(2, 100, 900).output).toBe(900);
  });
});
