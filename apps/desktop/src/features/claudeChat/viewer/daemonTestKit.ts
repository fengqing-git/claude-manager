// Test doubles for tabs on the daemon's engine: a client whose `chat.*` answers are scripted and
// whose `chat.watch` streams the test drives frame by frame. Only tests import this.
import { vi } from 'vitest';
import type { ChatWatch, ChatWatchHandlers, ConnectionState } from '@/ipc/client';
import { DaemonError } from '@/ipc/errors';
import type { ApiError, ChatHost, WatchChatParams } from '@/ipc/types';

type ConnectionStateLike = ConnectionState;

type Answer = (params: unknown) => unknown;

export class FakeWatch implements ChatWatch {
  isClosed = false;
  private viewerId: string | null = null;

  constructor(
    readonly params: WatchChatParams,
    readonly handlers: ChatWatchHandlers,
  ) {}

  viewer(): string | null {
    return this.viewerId;
  }

  close(): void {
    this.isClosed = true;
  }

  watching(viewer = 'main:tab'): this {
    this.viewerId = viewer;
    if (!this.isClosed) this.handlers.onWatching?.(viewer);
    return this;
  }

  push(frame: 'opened' | 'events' | 'desktop' | 'appRequest' | 'followed', value: unknown): this {
    if (this.isClosed) return this;
    const { handlers } = this;
    if (frame === 'opened') handlers.onOpened(value as never);
    else if (frame === 'events') handlers.onEvents(value as never);
    else if (frame === 'desktop') handlers.onDesktop?.(value as never);
    else if (frame === 'appRequest') handlers.onAppRequest?.(value as never);
    else handlers.onFollowed?.(value as never);
    return this;
  }

  end(error: ApiError): void {
    if (this.isClosed) return;
    this.isClosed = true;
    this.handlers.onEnd(error);
  }
}

/** A client whose answers each test writes, and which writes down every call. */
export class FakeChatClient {
  readonly calls: { method: string; params: unknown }[] = [];
  readonly watches: FakeWatch[] = [];
  private answers = new Map<string, Answer>([['chat.hello', () => HELLO]]);
  private state: ConnectionStateLike = 'connected';
  private listeners = new Set<(state: ConnectionStateLike) => void>();

  answer(method: string, answer: Answer): this {
    this.answers.set(method, answer);
    return this;
  }

  /** Every call of `method` so far, its parameters. */
  sent(method: string): unknown[] {
    return this.calls.filter((call) => call.method === method).map((call) => call.params);
  }

  readonly call = vi.fn(async (method: string, params: unknown) => {
    this.calls.push({ method, params });
    const answer = this.answers.get(method);
    if (!answer) {
      throw new DaemonError({
        code: 'invalid_request',
        message: 'unsupported',
        params: { reason: 'unsupported' },
      });
    }
    return answer(params);
  }) as never;

  readonly watchChat = (params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch => {
    const watch = new FakeWatch(params, handlers);
    this.watches.push(watch);
    return watch;
  };

  /** The watch opened last; the test drives it. */
  get watch(): FakeWatch {
    const last = this.watches[this.watches.length - 1];
    if (!last) throw new Error('no watch was opened');
    return last;
  }

  connectionState(): ConnectionStateLike {
    return this.state;
  }

  onConnectionChange(listener: (state: ConnectionStateLike) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  connect(state: ConnectionStateLike): void {
    this.state = state;
    for (const listener of [...this.listeners]) listener(state);
  }
}

/** What the daemon says to `chat.hello` unless a test says otherwise. */
export const HELLO = {
  protocol: 1,
  minProtocol: 1,
  capabilities: ['terminal', 'desktopControls', 'images', 'queue', 'itemText'],
};

/** A host none of whose programs started yet, as `chatHost.create` gives it. */
export function freshHost(id: string, instance: string, cwd = '/work'): ChatHost {
  return {
    id,
    instance,
    cwd,
    record: {},
    revision: 1,
    appVersion: '0.1.0',
    state: { kind: 'live' },
    terminal: null,
    bridge: null,
    engine: 'app',
    chat: null,
  };
}

/** Lets every promise already settled run its handlers. */
export async function settle(times = 6): Promise<void> {
  for (let index = 0; index < times; index += 1) await Promise.resolve();
}
