import { afterEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '../errors';
import type { DaemonEvent, TeamJobItem } from '../types';
import { createInitialState } from './fixtures';
import { createMockConnection } from './index';
import { MockRuntime } from './runtime';
import { MockTranscripts } from './teamTranscript';

const INPUT = { isLive: true, canContinue: true };

function store(count: number) {
  const runtime = new MockRuntime(createInitialState(), { live: false, latency: 0 });
  const transcripts = new MockTranscripts(runtime, () => INPUT);
  const items: TeamJobItem[] = Array.from({ length: count }, (_, index) => ({
    kind: 'text',
    text: `line ${index + 1}`,
  }));
  transcripts.seed('t1', items, 0, 60_000);
  return { runtime, transcripts };
}

const seqs = (events: readonly { seq: number }[]) => events.map((event) => event.seq);

describe('a task transcript in the mock', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('answers with the latest events, oldest first, when asked for no place', () => {
    const { transcripts } = store(12);
    const page = transcripts.page({ job: 't1', limit: 5 });
    expect(seqs(page.events)).toEqual([8, 9, 10, 11, 12]);
    expect(page).toMatchObject({
      next: 13,
      first: 1,
      hasEarlier: true,
      hasLater: false,
      input: INPUT,
    });
    expect(transcripts.page({ job: 't1' }).events).toHaveLength(12);
  });

  it('pages back with before and forward with after', () => {
    const { transcripts } = store(12);
    const above = transcripts.page({ job: 't1', before: 8, limit: 5 });
    expect(seqs(above.events)).toEqual([3, 4, 5, 6, 7]);
    expect(above.hasEarlier).toBe(true);
    expect(transcripts.page({ job: 't1', before: 3, limit: 5 })).toMatchObject({
      hasEarlier: false,
    });
    const since = transcripts.page({ job: 't1', after: 4, limit: 5 });
    expect(seqs(since.events)).toEqual([5, 6, 7, 8, 9]);
    expect(since).toMatchObject({ hasLater: true, hasEarlier: true });
    const rest = transcripts.page({ job: 't1', after: 9, limit: 5 });
    expect(seqs(rest.events)).toEqual([10, 11, 12]);
    expect(rest.hasLater).toBe(false);
    expect(transcripts.page({ job: 't1', after: 12 })).toMatchObject({
      events: [],
      hasLater: false,
      next: 13,
    });
  });

  it('keeps a page within 1 to 1,000 events', () => {
    const { transcripts } = store(1200);
    expect(transcripts.page({ job: 't1', limit: 5000 }).events).toHaveLength(1000);
    expect(transcripts.page({ job: 't1', limit: 0 }).events).toHaveLength(1);
    expect(transcripts.page({ job: 't1', after: 0 }).events).toHaveLength(400);
  });

  it('drops the oldest past its limit and says where it starts', () => {
    const { transcripts } = store(5003);
    const page = transcripts.page({ job: 't1', after: 0, limit: 2 });
    expect(page.first).toBe(4);
    expect(seqs(page.events)).toEqual([4, 5]);
    expect(page.hasEarlier).toBe(false);
  });

  it('sends new events in batches a few times a second, numbered on from the last', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const { runtime, transcripts } = store(3);
    runtime.setConnection('connected');
    const heard: DaemonEvent[] = [];
    runtime.subscribe((event) => heard.push(event));
    transcripts.append('t1', [{ kind: 'thinking', text: 'a' }]);
    transcripts.append('t1', [{ kind: 'text', text: 'b' }]);
    await vi.advanceTimersByTimeAsync(100);
    expect(heard.filter((event) => event.event === 'team.jobEvents')).toEqual([]);
    await vi.advanceTimersByTimeAsync(200);
    const batches = heard.flatMap((event) =>
      event.event === 'team.jobEvents' ? [event.data] : [],
    );
    expect(batches).toHaveLength(1);
    expect(batches[0]).toMatchObject({ job: 't1', next: 6, input: INPUT });
    expect(seqs(batches[0]?.events ?? [])).toEqual([4, 5]);
    runtime.dispose();
  });

  it('pages the sample tasks through team.transcript, with how messages reach each helper', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const long = await client.call('team.transcript', { job: 'tl0ng' });
    expect(long.events.length).toBeGreaterThanOrEqual(100);
    expect(long.events[0]?.seq).toBe(1);
    expect(long.events.at(-1)?.item).toMatchObject({ kind: 'finished', isError: false });
    const kinds = new Set(long.events.map((event) => event.item.kind));
    for (const kind of ['started', 'message', 'delivery', 'thinking', 'text', 'tool', 'todos']) {
      expect(kinds).toContain(kind);
    }
    expect(
      long.events.some((event) => event.item.kind === 'toolResult' && event.item.isError),
    ).toBe(true);
    expect(long.input).toEqual({ isLive: true, canContinue: true });
    expect((await client.call('team.transcript', { job: 'ta1x7' })).input).toEqual({
      isLive: false,
      canContinue: true,
    });
    expect((await client.call('team.transcript', { job: 'tc8x2' })).input.canContinue).toBe(false);
    const running = await client.call('team.transcript', { job: 't7k2a' });
    expect(running.events.at(-1)?.item).toMatchObject({ kind: 'tool', name: 'Edit' });
    await expect(client.call('team.transcript', { job: 'tzzz' })).rejects.toBeInstanceOf(
      DaemonError,
    );
    dispose();
  });
});
