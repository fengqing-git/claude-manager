import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '../errors';
import type { TeamJobItem } from '../types';
import { createMockConnection } from './index';

// A 2×3 PNG: the signature and the IHDR chunk are all the mock reads.
const PNG = btoa(
  String.fromCharCode(
    0x89,
    0x50,
    0x4e,
    0x47,
    0x0d,
    0x0a,
    0x1a,
    0x0a,
    0x00,
    0x00,
    0x00,
    0x0d,
    0x49,
    0x48,
    0x44,
    0x52,
    0x00,
    0x00,
    0x00,
    0x02,
    0x00,
    0x00,
    0x00,
    0x03,
    0x08,
    0x02,
    0x00,
    0x00,
    0x00,
  ),
);

async function code(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    return error instanceof DaemonError ? error.apiError.code : 'other';
  }
  return 'none';
}

async function connect() {
  const connection = createMockConnection({ live: false, latency: 0 });
  await vi.advanceTimersByTimeAsync(1);
  const { client } = connection;
  const items = async (job: string) =>
    (await client.call('team.transcript', { job, limit: 1000 })).events.map((event) => event.item);
  const deliveries = async (job: string, id: string) =>
    (await items(job)).flatMap((item) =>
      item.kind === 'delivery' && item.id === id ? [item.state] : [],
    );
  const state = async (job: string) =>
    (await client.call('team.jobs', null)).find((candidate) => candidate.id === job)?.state;
  return { ...connection, items, deliveries, state };
}

/** Moves the clock a second at a time until `isMet`, for at most `limit` milliseconds. */
async function until(isMet: () => Promise<boolean>, limit = 120_000): Promise<void> {
  for (let waited = 0; waited < limit; waited += 1000) {
    if (await isMet()) return;
    await vi.advanceTimersByTimeAsync(1000);
  }
  throw new Error('never happened');
}

const lastOf = (items: readonly TeamJobItem[], kind: TeamJobItem['kind']) =>
  items.filter((item) => item.kind === kind).at(-1);

describe('messages from the user to a helper in the mock', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('reach a live helper at its next step: queued, sent, delivered, then read', async () => {
    const { client, items, deliveries, dispose } = await connect();
    const steered = await client.call('team.steer', {
      job: 't7k2a',
      message: '密碼欄也要能按 Enter 送出',
      images: [],
      when: 'now',
    });
    expect(steered).toMatchObject({ state: 'queued', job: { id: 't7k2a', state: 'working' } });
    expect(lastOf(await items('t7k2a'), 'message')).toMatchObject({
      from: 'user',
      text: '密碼欄也要能按 Enter 送出',
      id: steered.id,
    });
    expect(await deliveries('t7k2a', steered.id)).toEqual(['queued']);
    await vi.advanceTimersByTimeAsync(400);
    expect(await deliveries('t7k2a', steered.id)).toEqual(['queued', 'sent']);
    await vi.advanceTimersByTimeAsync(1100);
    expect(await deliveries('t7k2a', steered.id)).toEqual(['queued', 'sent', 'delivered']);
    await vi.advanceTimersByTimeAsync(700);
    expect(lastOf(await items('t7k2a'), 'text')).toMatchObject({
      text: expect.stringContaining('密碼欄也要能按 Enter 送出'),
    });
    dispose();
  });

  it('wait for the run to end when the helper reads none while it works', async () => {
    const { client, items, deliveries, state, dispose } = await connect();
    const steered = await client.call('team.steer', {
      job: 'ta1x7',
      message: 'POST 也加上 idempotency key 再重試',
      images: [],
      when: 'after_run',
    });
    expect(steered.job.state).toBe('working');
    await vi.advanceTimersByTimeAsync(10_000);
    expect(await deliveries('ta1x7', steered.id)).toEqual(['queued']);
    await until(async () => (await deliveries('ta1x7', steered.id)).includes('delivered'));
    const after = await items('ta1x7');
    const finished = after.findIndex((item) => item.kind === 'finished');
    const delivered = after.findIndex(
      (item) => item.kind === 'delivery' && item.id === steered.id && item.state === 'delivered',
    );
    expect(finished).toBeGreaterThan(0);
    expect(delivered).toBeGreaterThan(finished);
    expect(after.slice(finished).some((item) => item.kind === 'started')).toBe(true);
    expect(await state('ta1x7')).toBe('working');
    await until(async () => (await state('ta1x7')) === 'done');
    dispose();
  });

  it('interrupt the run at the end of its step, then go on with the message', async () => {
    const { client, deliveries, state, dispose } = await connect();
    const steered = await client.call('team.steer', {
      job: 'ta1x7',
      message: '先停一下，重試次數改成 5',
      images: [],
      when: 'interrupt',
    });
    expect(steered.job.state).toBe('pausing');
    await vi.advanceTimersByTimeAsync(1300);
    expect(await state('ta1x7')).toBe('paused');
    await vi.advanceTimersByTimeAsync(400);
    expect(await state('ta1x7')).toBe('working');
    await vi.advanceTimersByTimeAsync(500);
    expect(await deliveries('ta1x7', steered.id)).toEqual(['queued', 'delivered']);
    dispose();
  });

  it('start another run of a task that stopped and can go on', async () => {
    const { client, items, deliveries, state, dispose } = await connect();
    const steered = await client.call('team.steer', {
      job: 't3q9b',
      message: '錯誤碼表格再加上 HTTP 狀態碼',
      images: [],
      when: 'now',
    });
    expect(steered.job.state).toBe('working');
    await vi.advanceTimersByTimeAsync(500);
    expect(await deliveries('t3q9b', steered.id)).toEqual(['queued', 'delivered']);
    expect(lastOf(await items('t3q9b'), 'started')).toBeDefined();
    await until(async () => (await state('t3q9b')) === 'done', 30_000);
    dispose();
  });

  it('refuse what cannot reach the helper', async () => {
    const { client, dispose } = await connect();
    const steer = (job: string, message: string, images: string[] = []) =>
      client.call('team.steer', { job, message, images, when: 'now' });
    expect(await code(steer('tc8x2', '還在嗎？'))).toBe('invalid_request');
    expect(await code(steer('t3q9b', '   '))).toBe('invalid_request');
    expect(await code(steer('t3q9b', 'x'.repeat(32 * 1024 + 1)))).toBe('invalid_request');
    expect(await code(steer('t3q9b', '看這張', ['img-nope']))).toBe('invalid_request');
    expect(await code(steer('tzzz', 'hi'))).toBe('not_found');
    dispose();
  });

  it('holds photos for the next message of their task, once', async () => {
    const { client, items, dispose } = await connect();
    const added = await client.call('team.addImage', { job: 't7k2a', data: PNG });
    expect(added.image).toMatchObject({ mediaType: 'image/png', width: 2, height: 3 });
    expect(added.image.thumbnail).toMatch(/^data:image\/png;base64,/);
    expect(await code(client.call('team.addImage', { job: 't7k2a', data: btoa('GIF7a') }))).toBe(
      'invalid_request',
    );
    expect(
      await code(
        client.call('team.steer', { job: 't3q9b', message: '', images: [added.id], when: 'now' }),
      ),
    ).toBe('invalid_request');
    await client.call('team.steer', { job: 't7k2a', message: '', images: [added.id], when: 'now' });
    expect(lastOf(await items('t7k2a'), 'message')).toMatchObject({
      text: '',
      images: [added.image],
    });
    expect(
      await code(
        client.call('team.steer', {
          job: 't7k2a',
          message: 'again',
          images: [added.id],
          when: 'now',
        }),
      ),
    ).toBe('invalid_request');
    dispose();
  });
});
