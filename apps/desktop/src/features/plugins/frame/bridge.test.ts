import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { PluginPlace } from '@/ipc/types';
import { FrameBridge, type FrameBridgeOptions } from './bridge';
import { MAX_HELD_MESSAGES, MAX_MESSAGE_BYTES, type PluginAppearance } from './protocol';

const APPEARANCE: PluginAppearance = {
  theme: 'dark',
  locale: 'zh-TW',
  reducedMotion: false,
  variables: { '--cm-text': 'rgb(242, 242, 244)' },
};

const open: MessagePort[] = [];

afterEach(() => {
  for (const port of open.splice(0)) port.close();
});

/** A bridge whose frame is played by the test: `page` is the page's end of the port. */
function setup(where: PluginPlace = 'settings', patch: Partial<FrameBridgeOptions> = {}) {
  const received: Record<string, unknown>[] = [];
  const handed: unknown[] = [];
  const calls: string[] = [];
  const page: { port: MessagePort | null } = { port: null };
  let now = 0;
  const options: FrameBridgeOptions = {
    page: 'forecast',
    where,
    appearance: () => APPEARANCE,
    call: async (json) => {
      calls.push(json);
    },
    isRunning: () => true,
    onConnect: vi.fn(),
    onNeedsNewerApp: vi.fn(),
    onHeight: vi.fn(),
    post: (_target, message, transfer) => {
      handed.push(message);
      const port = transfer[0] as MessagePort;
      open.push(port);
      page.port = port;
      port.onmessage = (event) => received.push(event.data);
    },
    now: () => now,
    ...patch,
  };
  const bridge = new FrameBridge(options);
  return {
    bridge,
    options,
    page,
    received,
    handed,
    calls,
    send: (data: unknown) => page.port?.postMessage(data),
    advance: (ms: number) => {
      now += ms;
    },
  };
}

const answers = (received: Record<string, unknown>[]) =>
  received.filter((message) => message.type === 'sent');

describe('connecting', () => {
  it('hands the page a port and tells it its page, place and look first', async () => {
    const { bridge, options, handed, received } = setup('toolbar');
    bridge.connect(window, 1);
    expect(handed).toEqual([{ type: 'cm-plugin:port', bridge: 1 }]);
    expect(options.onConnect).toHaveBeenCalledOnce();
    await vi.waitFor(() =>
      expect(received[0]).toEqual({
        type: 'init',
        page: 'forecast',
        where: 'toolbar',
        appearance: APPEARANCE,
      }),
    );
  });

  it('asks for a newer app when the page speaks another bridge', () => {
    const { bridge, options, handed } = setup();
    bridge.connect(window, 2);
    expect(handed).toEqual([]);
    expect(options.onNeedsNewerApp).toHaveBeenCalledOnce();
    expect(bridge.isConnected).toBe(false);
  });

  it('closes the old port when the page connects again, and limits how often', async () => {
    const { bridge, page, calls, advance } = setup();
    bridge.connect(window, 1);
    const first = page.port;
    bridge.connect(window, 1);
    expect(page.port).not.toBe(first);
    first?.postMessage({ type: 'message', id: 1, json: '"old"' });
    page.port?.postMessage({ type: 'message', id: 2, json: '"new"' });
    await vi.waitFor(() => expect(calls).toEqual(['"new"']));
    // A page that churns connections gets no more ports for the rest of the second.
    const handedBefore = page.port;
    for (let count = 0; count < 10; count += 1) bridge.connect(window, 1);
    const churned = page.port;
    expect(churned).not.toBe(handedBefore);
    advance(1000);
    bridge.connect(window, 1);
    expect(page.port).not.toBe(churned);
  });
});

describe('messages from the page', () => {
  it('reach the plugin as the JSON text alone, whatever else they name', async () => {
    const { bridge, send, calls, received } = setup();
    bridge.connect(window, 1);
    send({ type: 'message', id: 'a', json: '{"q":1}', plugin: 'other', page: 'other' });
    await vi.waitFor(() => expect(answers(received)).toEqual([{ type: 'sent', id: 'a' }]));
    expect(calls).toEqual(['{"q":1}']);
  });

  it('are refused past 1 MiB without reaching the plugin', async () => {
    const { bridge, send, calls, received } = setup();
    bridge.connect(window, 1);
    send({ type: 'message', id: 1, json: 'x'.repeat(MAX_MESSAGE_BYTES + 1) });
    await vi.waitFor(() =>
      expect(answers(received)).toEqual([{ type: 'sent', id: 1, error: 'too-large' }]),
    );
    expect(calls).toEqual([]);
  });

  it('are refused past 30 a second', async () => {
    const { bridge, send, calls, received, advance } = setup();
    bridge.connect(window, 1);
    for (let id = 0; id < 40; id += 1) send({ type: 'message', id, json: '{}' });
    await vi.waitFor(() => expect(answers(received)).toHaveLength(40));
    expect(calls).toHaveLength(30);
    expect(answers(received).filter((answer) => answer.error === 'too-often')).toHaveLength(10);
    advance(1000);
    send({ type: 'message', id: 'later', json: '{}' });
    await vi.waitFor(() => expect(calls).toHaveLength(31));
  });

  it('get no answer and do nothing when they are not what the bridge knows', async () => {
    const { bridge, send, calls, received } = setup();
    bridge.connect(window, 1);
    for (const data of [
      'text',
      { type: 'message', id: { a: 1 }, json: '{}' },
      { type: 'message', id: 1, json: 5 },
      { type: 'invoke', cmd: 'plugin_window_call' },
      { type: 'init', page: 'other' },
    ]) {
      send(data);
    }
    send({ type: 'message', id: 'last', json: '{}' });
    await vi.waitFor(() => expect(answers(received)).toEqual([{ type: 'sent', id: 'last' }]));
    expect(calls).toEqual(['{}']);
  });

  it('say when the plugin is not running, or the daemon refused', async () => {
    let running = false;
    const failures = [
      new DaemonError(apiError('rate_limited', 'slow down')),
      new DaemonError(apiError('plugin_unavailable', 'stopped')),
      new Error('boom'),
    ];
    const { bridge, send, received, calls } = setup('sidebar', {
      isRunning: () => running,
      call: async (json) => {
        calls.push(json);
        const failure = failures.shift();
        if (failure) throw failure;
      },
    });
    bridge.connect(window, 1);
    send({ type: 'message', id: 0, json: '{}' });
    await vi.waitFor(() => expect(answers(received)).toHaveLength(1));
    running = true;
    for (let id = 1; id <= 3; id += 1) send({ type: 'message', id, json: '{}' });
    await vi.waitFor(() => expect(answers(received)).toHaveLength(4));
    expect(answers(received)).toEqual([
      { type: 'sent', id: 0, error: 'not-running' },
      { type: 'sent', id: 1, error: 'too-often' },
      { type: 'sent', id: 2, error: 'not-running' },
      { type: 'sent', id: 3, error: 'failed' },
    ]);
    expect(calls).toHaveLength(3);
  });

  it('size settings and toolbar pages within limits, and nothing else', async () => {
    const sized = setup('settings');
    sized.bridge.connect(window, 1);
    sized.send({ type: 'height', px: 5000 });
    await vi.waitFor(() => expect(sized.options.onHeight).toHaveBeenCalledWith(1200));
    const filled = setup('sidebar');
    filled.bridge.connect(window, 1);
    filled.send({ type: 'height', px: 300 });
    filled.send({ type: 'message', id: 'after', json: '{}' });
    await vi.waitFor(() => expect(answers(filled.received)).toHaveLength(1));
    expect(filled.options.onHeight).not.toHaveBeenCalled();
  });
});

describe('messages from the plugin', () => {
  it('wait for the page to connect, within limits, in order', async () => {
    const { bridge, received } = setup();
    for (let index = 0; index < MAX_HELD_MESSAGES + 5; index += 1) bridge.deliver(`${index}`);
    bridge.deliver('x'.repeat(5 * 1024 * 1024));
    bridge.connect(window, 1);
    await vi.waitFor(() =>
      expect(received.filter((message) => message.type === 'message')).toHaveLength(
        MAX_HELD_MESSAGES,
      ),
    );
    const delivered = received.filter((message) => message.type === 'message');
    expect(delivered.map((message) => message.json)).toEqual(
      Array.from({ length: MAX_HELD_MESSAGES }, (_, index) => `${index}`),
    );
    expect(received[0]?.type).toBe('init');
  });

  it('stop at once when the frame closes', async () => {
    const { bridge, page, calls, received } = setup();
    bridge.connect(window, 1);
    const port = page.port;
    bridge.close();
    bridge.deliver('{"late":true}');
    port?.postMessage({ type: 'message', id: 1, json: '{}' });
    bridge.connect(window, 1);
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(calls).toEqual([]);
    expect(received.filter((message) => message.type === 'message')).toEqual([]);
    expect(bridge.isConnected).toBe(false);
  });
});
