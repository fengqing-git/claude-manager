import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TeamInput, TeamJobEvent, TeamTranscript, TeamTranscriptQuery } from '@/ipc/types';
import { firstGap, mergeEvents, TranscriptStore } from './transcriptStore';

const INPUT: TeamInput = { isLive: true, canContinue: true };

function event(seq: number): TeamJobEvent {
  return { seq, at: '2026-11-17T08:00:00Z', item: { kind: 'text', text: `e${seq}` } };
}

function range(from: number, to: number): TeamJobEvent[] {
  return Array.from({ length: to - from + 1 }, (_, index) => event(from + index));
}

/** A daemon that holds events `first`..`last` and answers as `team.transcript` does. */
function daemon(first: number, last: number) {
  const held = { first, last };
  const queries: TeamTranscriptQuery[] = [];
  const fetch = vi.fn(async (query: TeamTranscriptQuery): Promise<TeamTranscript> => {
    queries.push(query);
    const limit = query.limit ?? 400;
    let events: TeamJobEvent[];
    if (query.after !== undefined) {
      events = range(Math.max(query.after + 1, held.first), held.last).slice(0, limit);
    } else {
      const end = query.before !== undefined ? query.before - 1 : held.last;
      events = range(held.first, end).slice(-limit);
    }
    const lastSent = events[events.length - 1]?.seq ?? 0;
    return {
      job: 't1',
      events,
      next: held.last + 1,
      first: held.first,
      hasEarlier: (events[0]?.seq ?? held.first) > held.first,
      hasLater: lastSent > 0 && lastSent < held.last,
      input: INPUT,
    };
  });
  return { held, queries, fetch };
}

const seqs = (store: TranscriptStore) => store.get('t1')?.events.map((each) => each.seq) ?? [];
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

afterEach(() => {
  vi.useRealTimers();
});

describe('merging events', () => {
  it('keeps each seq once, in order', () => {
    expect(mergeEvents(range(1, 3), [event(3), event(2), event(4)]).map((e) => e.seq)).toEqual([
      1, 2, 3, 4,
    ]);
    expect(mergeEvents(range(3, 4), range(1, 2)).map((e) => e.seq)).toEqual([1, 2, 3, 4]);
    const held = range(1, 2);
    expect(mergeEvents(held, [])).toBe(held);
  });

  it('finds the first gap, the tail’s included', () => {
    expect(firstGap([event(1), event(2), event(5)], 6)).toBe(2);
    expect(firstGap(range(1, 3), 4)).toBeNull();
    expect(firstGap(range(1, 3), 9)).toBe(3);
    expect(firstGap([], 9)).toBeNull();
  });
});

describe('a followed transcript', () => {
  it('reads the latest page when opened', async () => {
    const { fetch, queries } = daemon(1, 10);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    expect(store.get('t1')?.status).toBe('loading');
    await settle();
    expect(queries).toEqual([{ job: 't1', limit: 400 }]);
    expect(store.get('t1')).toMatchObject({ status: 'ready', next: 11, input: INPUT });
    expect(seqs(store)).toEqual(range(1, 10).map((e) => e.seq));
  });

  it('adds what comes live and ignores what it already has', async () => {
    const { fetch, held } = daemon(1, 3);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    await settle();
    held.last = 5;
    store.receive({ job: 't1', events: range(4, 5), next: 6, input: INPUT });
    store.receive({ job: 't1', events: range(3, 5), next: 6, input: INPUT });
    expect(seqs(store)).toEqual([1, 2, 3, 4, 5]);
    expect(fetch).toHaveBeenCalledTimes(1);
    store.receive({ job: 'other', events: range(6, 6), next: 7, input: INPUT });
    expect(seqs(store)).toEqual([1, 2, 3, 4, 5]);
  });

  it('fills a gap from the daemon, also one only `next` shows', async () => {
    const { fetch, held, queries } = daemon(1, 3);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    await settle();
    held.last = 8;
    store.receive({ job: 't1', events: range(7, 8), next: 9, input: INPUT });
    await settle();
    expect(queries[1]).toEqual({ job: 't1', after: 3, limit: 1000 });
    expect(seqs(store)).toEqual(range(1, 8).map((e) => e.seq));
    held.last = 12;
    // Too big to send: nothing in it, and `next` says how far it got.
    store.receive({ job: 't1', events: [], next: 13, input: INPUT });
    await settle();
    expect(queries[2]).toEqual({ job: 't1', after: 8, limit: 1000 });
    expect(seqs(store)).toEqual(range(1, 12).map((e) => e.seq));
  });

  it('keeps asking while the daemon has more', async () => {
    const { fetch, held } = daemon(1, 2);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    await settle();
    held.last = 2500;
    store.receive({ job: 't1', events: [], next: 2501, input: INPUT });
    for (let round = 0; round < 4; round += 1) await settle();
    expect(seqs(store)).toHaveLength(2500);
    expect(fetch).toHaveBeenCalledTimes(4);
  });

  it('stops asking about a gap the daemon cannot fill', async () => {
    const { fetch } = daemon(1, 3);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    await settle();
    store.receive({ job: 't1', events: [event(9)], next: 10, input: INPUT });
    await settle();
    await settle();
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(seqs(store)).toEqual([1, 2, 3, 9]);
  });

  it('says when older events were dropped, and reads earlier pages on request', async () => {
    const { fetch, queries } = daemon(301, 1000);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    await settle();
    expect(store.get('t1')).toMatchObject({ first: 301, hasEarlier: true });
    expect(seqs(store)[0]).toBe(601);
    store.loadEarlier('t1');
    store.loadEarlier('t1');
    await settle();
    expect(queries[1]).toEqual({ job: 't1', before: 601, limit: 400 });
    expect(queries).toHaveLength(2);
    expect(store.get('t1')).toMatchObject({ hasEarlier: false, isLoadingEarlier: false });
    expect(seqs(store)[0]).toBe(301);
  });

  it('holds at most its limit, the oldest going first', async () => {
    const { fetch, held } = daemon(1, 8);
    const store = new TranscriptStore(fetch, 10);
    store.open('t1');
    await settle();
    held.last = 14;
    store.receive({ job: 't1', events: range(9, 14), next: 15, input: INPUT });
    expect(seqs(store)).toEqual(range(5, 14).map((e) => e.seq));
    expect(store.get('t1')?.hasEarlier).toBe(true);
  });

  it('reads what came meanwhile once the stream starts again', async () => {
    const { fetch, held, queries } = daemon(1, 3);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    await settle();
    held.last = 6;
    store.resync('t1');
    await settle();
    expect(queries[1]).toEqual({ job: 't1', after: 3, limit: 1000 });
    expect(seqs(store)).toEqual([1, 2, 3, 4, 5, 6]);
  });

  it('starts over when the daemon no longer knows what is held', async () => {
    const { fetch, held } = daemon(1, 6);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    await settle();
    held.last = 2;
    store.resync('t1');
    await settle();
    await settle();
    expect(seqs(store)).toEqual([1, 2]);
  });

  it('can try again after the first read failed', async () => {
    const { fetch } = daemon(1, 2);
    fetch.mockRejectedValueOnce(new Error('disconnected'));
    const store = new TranscriptStore(fetch);
    store.open('t1');
    await settle();
    expect(store.get('t1')?.status).toBe('failed');
    store.retry('t1');
    await settle();
    expect(store.get('t1')?.status).toBe('ready');
  });

  it('forgets a deleted task at once, late answers included', async () => {
    const { fetch } = daemon(1, 2);
    const store = new TranscriptStore(fetch);
    store.open('t1');
    store.forget('t1');
    await settle();
    expect(store.get('t1')).toBeUndefined();
    store.receive({ job: 't1', events: [event(3)], next: 4, input: INPUT });
    expect(store.get('t1')).toBeUndefined();
  });

  it('lets go of a task a while after the last view of it closed', async () => {
    vi.useFakeTimers();
    const { fetch } = daemon(1, 2);
    const store = new TranscriptStore(fetch);
    const close = store.open('t1');
    await vi.runOnlyPendingTimersAsync();
    close();
    const reopen = store.open('t1');
    await vi.advanceTimersByTimeAsync(60_000);
    expect(store.get('t1')).toBeDefined();
    reopen();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(store.get('t1')).toBeUndefined();
    store.receive({ job: 't1', events: [event(3)], next: 4, input: INPUT });
    expect(store.get('t1')).toBeUndefined();
  });
});
