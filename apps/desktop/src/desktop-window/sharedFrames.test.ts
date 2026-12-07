import { Channel } from '@tauri-apps/api/core';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { detectSharedFrames, SharedFrames } from './sharedFrames';

type Listener = (event: FakeEvent) => void;

interface FakeEvent extends Event {
  additionalData?: unknown;
  getBuffer(): ArrayBuffer;
}

/** WebView2's `chrome.webview`: a posted buffer is gone for the page once it is released. */
class FakeBridge {
  readonly listeners = new Set<Listener>();
  readonly released: ArrayBuffer[] = [];

  addEventListener(_type: string, listener: Listener): void {
    this.listeners.add(listener);
  }

  removeEventListener(_type: string, listener: Listener): void {
    this.listeners.delete(listener);
  }

  releaseBuffer(buffer: ArrayBuffer): void {
    this.released.push(buffer);
    structuredClone(buffer, { transfer: [buffer] });
  }

  post(additionalData: unknown, bytes: number[]): ArrayBuffer {
    const buffer = new Uint8Array(bytes).buffer;
    const event = { additionalData, getBuffer: () => buffer } as FakeEvent;
    for (const listener of [...this.listeners]) listener(event);
    return buffer;
  }
}

interface Internals {
  runCallback(id: number, data: unknown): void;
}

const internals = () =>
  (window as unknown as { __TAURI_INTERNALS__: Internals }).__TAURI_INTERNALS__;

/** What the page keeps of each message: frames as their bytes, read while still valid. */
function readable(message: unknown): unknown {
  return message instanceof ArrayBuffer ? [...new Uint8Array(message)] : message;
}

function setup() {
  mockIPC(() => undefined);
  const bridge = new FakeBridge();
  const target = new EventTarget();
  const warn = vi.fn();
  const frames = new SharedFrames({
    bridge: bridge as never,
    internals: internals(),
    target,
    warn,
  });
  const seen: unknown[] = [];
  const channel = new Channel<unknown>(
    frames.wrap((message) => {
      seen.push(readable(message));
    }),
  );
  frames.listen(channel.id);
  const plain = (index: number, message: unknown) =>
    internals().runCallback(channel.id, { message, index });
  const shared = (index: number, bytes: number[], channelId = channel.id) =>
    bridge.post({ channel: channelId, index }, bytes);
  return { bridge, frames, channel, seen, plain, shared, target, warn };
}

afterEach(() => clearMocks());

describe('shared frames', () => {
  it('delivers shared and plain messages in the order they were sent', () => {
    const { seen, plain, shared } = setup();
    shared(2, [3]);
    plain(1, { type: 'cursor' });
    expect(seen).toEqual([]);
    plain(0, new Uint8Array([1]).buffer);
    shared(3, [4]);
    plain(4, new Uint8Array([5]).buffer);
    expect(seen).toEqual([[1], { type: 'cursor' }, [3], [4], [5]]);
  });

  it('hands each shared buffer back once, after its message was handled', () => {
    const { bridge, seen, plain, shared } = setup();
    const late = shared(1, [2]);
    expect(bridge.released).toEqual([]);
    plain(0, new Uint8Array([1]).buffer);
    expect(seen).toEqual([[1], [2]]);
    expect(bridge.released).toEqual([late]);
    const next = shared(2, [9]);
    expect(bridge.released).toEqual([late, next]);
  });

  it('never gives back a buffer the shell sent the usual way', () => {
    const { bridge, seen, plain } = setup();
    plain(0, new Uint8Array([1]).buffer);
    expect(seen).toEqual([[1]]);
    expect(bridge.released).toEqual([]);
  });

  it('goes on in order after a handler throws, and still gives each buffer back once', () => {
    mockIPC(() => undefined);
    const bridge = new FakeBridge();
    const frames = new SharedFrames({
      bridge: bridge as never,
      internals: internals(),
      target: new EventTarget(),
      warn: vi.fn(),
    });
    const seen: unknown[] = [];
    const rethrown: (() => void)[] = [];
    vi.stubGlobal('queueMicrotask', (callback: () => void) => rethrown.push(callback));
    const channel = new Channel<unknown>(
      frames.wrap((message) => {
        seen.push(readable(message));
        if (seen.length === 1) throw new Error('refused');
      }),
    );
    frames.listen(channel.id);
    const first = bridge.post({ channel: channel.id, index: 0 }, [1]);
    const second = bridge.post({ channel: channel.id, index: 1 }, [2]);
    const third = bridge.post({ channel: channel.id, index: 2 }, [3]);
    expect(seen).toEqual([[1], [2], [3]]);
    expect(bridge.released).toEqual([first, second, third]);
    vi.unstubAllGlobals();
    expect(rethrown).toHaveLength(1);
    expect(rethrown[0]).toThrow('refused');
  });

  it('puts a frame fetched through the shell into the same order', () => {
    const { bridge, seen, plain, shared } = setup();
    shared(2, [3]);
    // The shell kept index 1 and the page fetched its bytes by command; it arrives as a plain buffer.
    plain(1, new Uint8Array([2]).buffer);
    expect(seen).toEqual([]);
    plain(0, new Uint8Array([1]).buffer);
    expect(seen).toEqual([[1], [2], [3]]);
    expect(bridge.released).toHaveLength(1);
  });

  it('ignores a buffer for another channel, and gives it back', () => {
    const { bridge, seen, shared, plain } = setup();
    const stray = shared(0, [7], 12345);
    expect(seen).toEqual([]);
    expect(bridge.released).toEqual([stray]);
    plain(0, new Uint8Array([1]).buffer);
    expect(seen).toEqual([[1]]);
  });

  it('ignores a buffer whose data is not a channel and an index', () => {
    const { bridge, seen } = setup();
    for (const data of [undefined, null, 'x', {}, { channel: 1 }]) bridge.post(data, [1]);
    bridge.post({ channel: -1, index: -1 }, [1]);
    expect(seen).toEqual([]);
    expect(bridge.released).toHaveLength(6);
  });

  it('gives back what never got its turn when the page goes away', () => {
    const { bridge, target, shared, seen } = setup();
    const first = shared(3, [1]);
    const second = shared(5, [2]);
    expect(bridge.released).toEqual([]);
    target.dispatchEvent(new Event('pagehide'));
    expect(bridge.released).toEqual([first, second]);
    expect(seen).toEqual([]);
  });

  it('stops listening when closed, and gives back what is held', () => {
    const { bridge, frames, shared } = setup();
    const held = shared(2, [1]);
    frames.close();
    expect(bridge.released).toEqual([held]);
    expect(bridge.listeners.size).toBe(0);
    frames.close();
    expect(bridge.released).toEqual([held]);
  });
});

describe('detecting shared buffers', () => {
  const target = new EventTarget();
  const bridge = {
    addEventListener: () => {},
    removeEventListener: () => {},
    releaseBuffer: () => {},
  };
  const scope = (extra: object) => Object.assign(target, extra);

  beforeEach(() => mockIPC(() => undefined));

  it('is off where WebView2 is not (macOS)', () => {
    const warn = vi.fn();
    expect(detectSharedFrames(scope({}), warn)).toBeNull();
    expect(detectSharedFrames(scope({ chrome: {} }), warn)).toBeNull();
    expect(warn).not.toHaveBeenCalled();
  });

  it('is off, and says why, when Tauri has no runCallback', () => {
    const warn = vi.fn();
    const found = detectSharedFrames(
      scope({ chrome: { webview: bridge }, __TAURI_INTERNALS__: {} }),
      warn,
    );
    expect(found).toBeNull();
    expect(warn).toHaveBeenCalledOnce();
  });

  it('is off without the bridge methods', () => {
    const found = detectSharedFrames(
      scope({ chrome: { webview: { addEventListener() {} } }, __TAURI_INTERNALS__: internals() }),
    );
    expect(found).toBeNull();
  });

  it('is on with the bridge and the real Tauri internals', () => {
    const found = detectSharedFrames(
      scope({ chrome: { webview: bridge }, __TAURI_INTERNALS__: internals() }),
    );
    expect(found).not.toBeNull();
  });

  it('finds the callback entry Tauri documents as its own: it moves the whole feature if it goes', () => {
    expect(typeof internals().runCallback).toBe('function');
    const received: unknown[] = [];
    const channel = new Channel<unknown>((message) => received.push(message));
    internals().runCallback(channel.id, { message: 'a', index: 0 });
    expect(received).toEqual(['a']);
  });
});
