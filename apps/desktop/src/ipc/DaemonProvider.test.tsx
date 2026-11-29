import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { Channel } from '@tauri-apps/api/core';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { act, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { sampleInstance, sampleSnapshot } from '@/test/fixtures';
import { DaemonProvider, useConnection, useDaemonEvents } from './DaemonProvider';
import { applyEvent } from './events';
import { createMockConnection } from './mock';
import { queryKeys } from './queryKeys';
import { createTauriDaemon } from './tauri/daemon';
import type { DaemonEvent, InstanceView } from './types';

interface Feed {
  deliver(event: DaemonEvent): void;
  stopped: boolean;
}

let nextConsumerId = 0;

function Consumer({ receive }: { receive: (event: DaemonEvent) => void }) {
  useDaemonEvents(receive);
  return null;
}

function status(kind: 'running' | 'stopped'): DaemonEvent {
  const view = sampleInstance('work');
  return {
    event: 'instance.status',
    data: { instance: view.instance.id, status: { ...view.status, state: { kind } } },
  };
}

function setup(receivers: ((event: DaemonEvent) => void)[], failFirst = false) {
  const consumers = receivers.map((receive) => ({ id: ++nextConsumerId, receive }));
  const connection = createMockConnection({ live: false, latency: 0 });
  const cache = new QueryClient({
    defaultOptions: { queries: { gcTime: Number.POSITIVE_INFINITY, retry: false } },
  });
  applyEvent(cache, { event: 'snapshot', data: sampleSnapshot() });
  const feeds: Feed[] = [];
  let attempts = 0;
  const subscribe = vi.spyOn(connection.client, 'subscribe').mockImplementation((deliver) => {
    attempts += 1;
    if (failFirst && attempts === 1) throw new Error('private subscription failure');
    const feed = { deliver, stopped: false };
    feeds.push(feed);
    return () => {
      feed.stopped = true;
    };
  });
  const rendered = render(
    <QueryClientProvider client={cache}>
      <DaemonProvider client={connection.client} host={connection.host}>
        {consumers.map(({ id, receive }) => (
          <Consumer key={id} receive={receive} />
        ))}
      </DaemonProvider>
    </QueryClientProvider>,
  );
  return {
    cache,
    feeds,
    subscribe,
    unmount() {
      rendered.unmount();
      connection.dispose();
      cache.clear();
    },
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

describe('daemon consumers', () => {
  it('keeps cache and other consumers current when one throws, then resubscribes once', async () => {
    const bad = vi.fn((event: DaemonEvent) => {
      if (event.event === 'instance.status' && event.data.status.state.kind === 'running') {
        throw new Error('private consumer failure');
      }
    });
    const received = vi.fn();
    const fixture = setup([bad, received]);
    const old = fixture.feeds[0];
    if (!old) throw new Error('missing feed');
    act(() => {
      expect(() => old.deliver(status('running'))).not.toThrow();
      old.deliver(status('stopped'));
    });
    expect(received.mock.calls.map(([event]) => event)).toEqual([
      status('running'),
      status('stopped'),
    ]);
    const views = () => fixture.cache.getQueryData<InstanceView[]>(queryKeys.instances);
    expect(
      views()?.find((view) => view.instance.id === sampleInstance('work').instance.id)?.status.state
        .kind,
    ).toBe('stopped');
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(fixture.subscribe).toHaveBeenCalledTimes(2);
    expect(old.stopped).toBe(true);
    const current = fixture.feeds[1];
    if (!current) throw new Error('missing replacement');
    act(() => {
      current.deliver({ event: 'snapshot', data: sampleSnapshot() });
      old.deliver(status('running'));
    });
    expect(received).toHaveBeenCalledTimes(3);
    expect(console.warn).toHaveBeenCalledWith(
      'Background service event consumer failed; refreshing its snapshot.',
    );
    expect(vi.mocked(console.warn).mock.calls.every((args) => args.length === 1)).toBe(true);
    fixture.unmount();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(fixture.subscribe).toHaveBeenCalledTimes(2);
  });

  it('recovers from a cache reducer failure without letting it escape the event callback', async () => {
    const received = vi.fn();
    const fixture = setup([received]);
    const original = fixture.feeds[0];
    if (!original) throw new Error('missing feed');
    vi.spyOn(fixture.cache, 'setQueryData').mockImplementationOnce(() => {
      throw new Error('private cache failure');
    });
    act(() => {
      expect(() => original.deliver(status('running'))).not.toThrow();
      original.deliver(status('stopped'));
    });
    expect(received).toHaveBeenCalledTimes(2);
    expect(console.warn).toHaveBeenCalledWith(
      'Background service cache update failed; refreshing its snapshot.',
    );
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(fixture.subscribe).toHaveBeenCalledTimes(2);
    fixture.unmount();
  });

  it('retries a failed initial subscription without a connection change', async () => {
    const received = vi.fn();
    const fixture = setup([received], true);
    expect(fixture.subscribe).toHaveBeenCalledTimes(1);
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(fixture.subscribe).toHaveBeenCalledTimes(2);
    const current = fixture.feeds[0];
    if (!current) throw new Error('missing retry');
    act(() => current.deliver({ event: 'snapshot', data: sampleSnapshot() }));
    expect(received).toHaveBeenCalledTimes(1);
    fixture.unmount();
  });

  it('cancels a pending recovery when the provider unmounts', async () => {
    const fixture = setup([
      () => {
        throw new Error('private consumer failure');
      },
    ]);
    const old = fixture.feeds[0];
    if (!old) throw new Error('missing feed');
    act(() => old.deliver(status('running')));
    fixture.unmount();
    old.deliver(status('stopped'));
    await vi.advanceTimersByTimeAsync(30_000);
    expect(fixture.subscribe).toHaveBeenCalledTimes(1);
    expect(old.stopped).toBe(true);
  });

  it('combines both consumer boundaries without duplicate or persistent recovery feeds', async () => {
    const feeds: Channel<unknown>[] = [];
    mockIPC((command, payload) => {
      if (command === 'connection_state') return { state: 'connecting' };
      if (command === 'events_subscribe') {
        feeds.push((payload as { channel: Channel<unknown> }).channel);
      }
      return null;
    });
    const connection = createMockConnection({ live: false, latency: 0 });
    const cache = new QueryClient({
      defaultOptions: { queries: { gcTime: Number.POSITIVE_INFINITY, retry: false } },
    });
    applyEvent(cache, { event: 'snapshot', data: sampleSnapshot() });
    const received = vi.fn();
    const rendered = render(
      <QueryClientProvider client={cache}>
        <DaemonProvider client={createTauriDaemon()} host={connection.host}>
          <Consumer
            receive={() => {
              throw new Error('persistent private failure');
            }}
          />
          <Consumer receive={received} />
        </DaemonProvider>
      </QueryClientProvider>,
    );
    const deliver = (channel: Channel<unknown>, index: number, event: DaemonEvent) => {
      (
        window as unknown as {
          __TAURI_INTERNALS__: { runCallback(id: number, data: unknown): void };
        }
      ).__TAURI_INTERNALS__.runCallback(channel.id, { index, message: event });
    };
    const original = feeds[0];
    if (!original) throw new Error('missing feed');
    act(() => deliver(original, 0, status('running')));
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(feeds).toHaveLength(2);
    const current = feeds[1];
    if (!current) throw new Error('missing replacement');
    act(() => {
      deliver(current, 0, { event: 'snapshot', data: sampleSnapshot() });
      deliver(current, 1, status('stopped'));
    });
    await act(() => vi.advanceTimersByTimeAsync(30_000));
    expect(feeds).toHaveLength(2);
    expect(received).toHaveBeenCalledTimes(3);
    expect(console.warn).toHaveBeenCalledTimes(1);
    rendered.unmount();
    act(() => deliver(current, 2, status('running')));
    await vi.advanceTimersByTimeAsync(30_000);
    expect(feeds).toHaveLength(2);
    expect(received).toHaveBeenCalledTimes(3);
    connection.dispose();
    cache.clear();
  });
});

describe('the connection state', () => {
  function Shown() {
    return <output>{useConnection().connection}</output>;
  }

  it('is not lost when it changes between the first render and the subscription', () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    // The first read says connecting; by the time anyone listens it has connected, and
    // nothing announces it again.
    let reads = 0;
    vi.spyOn(connection.client, 'connectionState').mockImplementation(() =>
      reads++ === 0 ? 'connecting' : 'connected',
    );
    vi.spyOn(connection.client, 'onConnectionChange').mockImplementation(() => () => {});
    const rendered = render(
      <QueryClientProvider client={new QueryClient()}>
        <DaemonProvider client={connection.client} host={connection.host}>
          <Shown />
        </DaemonProvider>
      </QueryClientProvider>,
    );
    expect(rendered.container.querySelector('output')?.textContent).toBe('connected');
    rendered.unmount();
  });
});
