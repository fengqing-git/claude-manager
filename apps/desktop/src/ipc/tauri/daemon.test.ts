import type { Channel } from '@tauri-apps/api/core';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { sampleInstance, sampleSnapshot } from '@/test/fixtures';
import type { ConnectionState } from '../client';
import type { DaemonEvent } from '../types';
import { createTauriDaemon } from './daemon';

function callback(id: number, data: unknown) {
  (
    window as unknown as {
      __TAURI_INTERNALS__: { runCallback(id: number, data: unknown): void };
    }
  ).__TAURI_INTERNALS__.runCallback(id, data);
}

function deliver(channel: Channel<unknown>, index: number, event: DaemonEvent) {
  callback(channel.id, { index, message: event });
}

function setup(
  subscribe: (attempt: number) => unknown = () => null,
  initialState: unknown = { state: 'connecting' },
) {
  const feeds: Channel<unknown>[] = [];
  let connectionCallback = 0;
  mockIPC((command, payload) => {
    if (command === 'plugin:event|listen') {
      connectionCallback = (payload as { handler: number }).handler;
      return 1;
    }
    if (command === 'connection_state') return initialState;
    if (command === 'events_subscribe') {
      feeds.push((payload as { channel: Channel<unknown> }).channel);
      return subscribe(feeds.length);
    }
    return null;
  });
  const client = createTauriDaemon();
  const changeConnection = (state: ConnectionState) =>
    callback(connectionCallback, { event: 'cm://connection', id: 1, payload: { state } });
  return { client, feeds, changeConnection };
}

function status(kind: 'running' | 'stopped'): DaemonEvent {
  const view = sampleInstance('work');
  return {
    event: 'instance.status',
    data: { instance: view.instance.id, status: { ...view.status, state: { kind } } },
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(console, 'warn').mockImplementation(() => {});
});

afterEach(() => {
  vi.clearAllTimers();
  vi.useRealTimers();
  clearMocks();
});

describe('daemon event subscription recovery', () => {
  it('isolates a throwing consumer, preserves Channel ordering, and requests one new snapshot', async () => {
    const { client, feeds } = setup();
    const bad = client.subscribe(() => {
      throw new Error('private diagnostic detail');
    });
    const received: DaemonEvent[] = [];
    const stop = client.subscribe((event) => received.push(event));
    await vi.advanceTimersByTimeAsync(0);
    expect(feeds).toHaveLength(1);
    const original = feeds[0];
    if (!original) throw new Error('missing feed');
    expect(() => {
      deliver(original, 0, status('running'));
      deliver(original, 1, status('stopped'));
    }).not.toThrow();
    expect(received).toEqual([status('running'), status('stopped')]);
    await vi.advanceTimersByTimeAsync(199);
    expect(feeds).toHaveLength(1);
    bad();
    await vi.advanceTimersByTimeAsync(1);
    expect(feeds).toHaveLength(2);
    const replacement = feeds[1];
    if (!replacement) throw new Error('missing replacement');
    deliver(replacement, 0, { event: 'snapshot', data: sampleSnapshot() });
    deliver(original, 2, status('running'));
    expect(received).toHaveLength(3);
    expect(console.warn).toHaveBeenCalledWith(
      'Background service event consumer failed; refreshing its snapshot.',
    );
    expect(vi.mocked(console.warn).mock.calls.every((args) => args.length === 1)).toBe(true);
    stop();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(feeds).toHaveLength(2);
  });

  it('retries failed registration with a capped backoff and stops after unsubscribe', async () => {
    const { client, feeds } = setup(() => Promise.reject(new Error('private failure')));
    const stop = client.subscribe(vi.fn());
    await vi.advanceTimersByTimeAsync(0);
    expect(feeds).toHaveLength(1);
    for (const delay of [200, 400, 800, 1_600, 3_000, 3_000]) {
      const attempts = feeds.length;
      await vi.advanceTimersByTimeAsync(delay - 1);
      expect(feeds).toHaveLength(attempts);
      await vi.advanceTimersByTimeAsync(1);
      expect(feeds).toHaveLength(attempts + 1);
    }
    stop();
    const attempts = feeds.length;
    await vi.advanceTimersByTimeAsync(30_000);
    expect(feeds).toHaveLength(attempts);
  });

  it('does not repeatedly resubscribe for a consumer that keeps failing on snapshots', async () => {
    const { client, feeds } = setup();
    const bad = client.subscribe(() => {
      throw new Error('persistent failure');
    });
    const received = vi.fn();
    const stop = client.subscribe(received);
    const original = feeds[0];
    if (!original) throw new Error('missing feed');
    deliver(original, 0, status('running'));
    await vi.advanceTimersByTimeAsync(200);
    const current = feeds[1];
    if (!current) throw new Error('missing replacement');
    deliver(current, 0, { event: 'snapshot', data: sampleSnapshot() });
    deliver(current, 1, status('stopped'));
    await vi.advanceTimersByTimeAsync(30_000);
    expect(feeds).toHaveLength(2);
    expect(received).toHaveBeenCalledTimes(3);
    expect(console.warn).toHaveBeenCalledTimes(1);
    bad();
    stop();
  });

  it('recovers after the first failed registration and ignores the failed channel', async () => {
    const { client, feeds } = setup((attempt) => {
      if (attempt === 1) return Promise.reject(new Error('temporary failure'));
      return null;
    });
    const received = vi.fn();
    const stop = client.subscribe(received);
    await vi.advanceTimersByTimeAsync(200);
    expect(feeds).toHaveLength(2);
    const [failed, current] = feeds;
    if (!failed || !current) throw new Error('missing feeds');
    deliver(failed, 0, status('running'));
    deliver(current, 0, { event: 'snapshot', data: sampleSnapshot() });
    deliver(current, 1, status('stopped'));
    expect(received).toHaveBeenCalledTimes(2);
    stop();
  });

  it('replaces the feed after reconnecting without duplicating the initial subscription', async () => {
    const { client, feeds, changeConnection } = setup();
    const received = vi.fn();
    const stop = client.subscribe(received);
    await vi.advanceTimersByTimeAsync(0);
    changeConnection('connected');
    expect(feeds).toHaveLength(1);
    changeConnection('reconnecting');
    changeConnection('connected');
    changeConnection('connected');
    expect(feeds).toHaveLength(2);
    const [old, current] = feeds;
    if (!old || !current) throw new Error('missing feeds');
    deliver(old, 0, status('running'));
    deliver(current, 0, status('stopped'));
    expect(received).toHaveBeenCalledExactlyOnceWith(status('stopped'));
    stop();
  });

  it('drops the feed while macOS asks about the keychain, and starts a new one once allowed', async () => {
    const { client, feeds, changeConnection } = setup();
    const received = vi.fn();
    const stop = client.subscribe(received);
    await vi.advanceTimersByTimeAsync(0);
    changeConnection('connected');
    changeConnection('waitingForKeychain');
    expect(client.connectionState()).toBe('waitingForKeychain');
    await vi.advanceTimersByTimeAsync(10_000);
    expect(feeds).toHaveLength(1);

    changeConnection('connected');
    expect(feeds).toHaveLength(2);
    const [old, current] = feeds;
    if (!old || !current) throw new Error('missing feeds');
    deliver(old, 0, status('running'));
    deliver(current, 0, status('stopped'));
    expect(received).toHaveBeenCalledExactlyOnceWith(status('stopped'));
    stop();
  });

  it('does not replace a live connection event with an older initial state response', async () => {
    let resolve = (_state: { state: ConnectionState }) => {};
    const pending = new Promise<{ state: ConnectionState }>((done) => {
      resolve = done;
    });
    const { client, feeds, changeConnection } = setup(() => null, pending);
    const received = vi.fn();
    const stop = client.subscribe(received);
    changeConnection('connected');
    resolve({ state: 'connecting' });
    await vi.advanceTimersByTimeAsync(0);
    expect(client.connectionState()).toBe('connected');
    expect(feeds).toHaveLength(1);
    const current = feeds[0];
    if (!current) throw new Error('missing feed');
    deliver(current, 0, status('stopped'));
    expect(received).toHaveBeenCalledExactlyOnceWith(status('stopped'));
    stop();
  });

  it('ignores a registration rejection after its subscriber has gone away', async () => {
    let reject = (_reason: Error) => {};
    const pending = new Promise<void>((_resolve, fail) => {
      reject = fail;
    });
    const { client, feeds } = setup((attempt) => (attempt === 1 ? pending : null));
    const stop = client.subscribe(vi.fn());
    stop();
    const current = client.subscribe(vi.fn());
    reject(new Error('obsolete failure'));
    await vi.advanceTimersByTimeAsync(10_000);
    expect(feeds).toHaveLength(2);
    expect(console.warn).not.toHaveBeenCalled();
    current();
  });
});

describe('the connection state', () => {
  it('is read once its events are heard, so a change in between is not lost', async () => {
    // The shell connects while the window is still registering its listener: that event
    // never reaches the window, and only a read made afterwards sees the new state.
    let isListening = false;
    mockIPC((command) => {
      if (command === 'plugin:event|listen') {
        return new Promise((resolve) =>
          setTimeout(() => {
            isListening = true;
            resolve(1);
          }, 10),
        );
      }
      if (command === 'connection_state') {
        return { state: isListening ? 'connected' : 'connecting' };
      }
      return null;
    });
    const client = createTauriDaemon();
    await vi.advanceTimersByTimeAsync(20);
    expect(client.connectionState()).toBe('connected');
  });
});
