import type { Channel } from '@tauri-apps/api/core';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ChatWatchHandlers } from '../client';
import type { ChatEventBatch, ChatRef, WatchChatParams } from '../types';
import { watchChat } from './chat';
import { createTauriDaemon } from './daemon';

interface TauriInternals {
  runCallback(id: number, data: unknown): void;
}

/** Delivers a message the way the shell does: through the Channel's callback, in order. */
function send(channel: Channel<unknown>, index: number, message: unknown): void {
  (window as unknown as { __TAURI_INTERNALS__: TauriInternals }).__TAURI_INTERNALS__.runCallback(
    channel.id,
    { index, message },
  );
}

/** Lets pending promise callbacks run. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const chat: ChatRef = {
  instance: '0194e3a0-0000-7000-8000-000000000001',
  session: '33333333-2222-4333-8444-555555555555',
};
const next: ChatRef = { ...chat, session: '44444444-2222-4333-8444-555555555555' };
const params: WatchChatParams = { chat, epoch: 'e1', after: 41, place: 'tab' };

function batch(seq: number): ChatEventBatch {
  return {
    chat,
    epoch: 'e1',
    events: [
      { seq, at: '2026-11-21T08:00:00Z', body: { kind: 'textAppended', id: 'a-1', text: 'hi' } },
    ],
    next: seq + 1,
  };
}

interface Recorded {
  command: string;
  payload: Record<string, unknown>;
}

/**
 * Records the shell commands, answering `chat_watch_open` with `handle` (or failing it), and
 * `chat_watch_ack` once `acks` lets it.
 */
function recordCommands(
  options: { handle?: Promise<number> | number; acks?: () => Promise<void> } = {},
) {
  const commands: Recorded[] = [];
  mockIPC((command, payload) => {
    commands.push({ command, payload: payload as Record<string, unknown> });
    if (command === 'chat_watch_open') return options.handle ?? 7;
    if (command === 'chat_watch_ack') return options.acks?.() ?? null;
    if (command === 'connection_state') return { state: 'connecting' };
    return null;
  });
  const channel = () =>
    commands.find(({ command }) => command === 'chat_watch_open')?.payload
      .channel as Channel<unknown>;
  const acks = () =>
    commands
      .filter(({ command }) => command === 'chat_watch_ack')
      .map(({ payload }) => payload.messages);
  return { commands, channel, acks };
}

type Handler<K extends keyof ChatWatchHandlers> = NonNullable<ChatWatchHandlers[K]>;

function handlers() {
  return {
    onWatching: vi.fn<Handler<'onWatching'>>(),
    onOpened: vi.fn<Handler<'onOpened'>>(),
    onEvents: vi.fn<Handler<'onEvents'>>(),
    onDesktop: vi.fn<Handler<'onDesktop'>>(),
    onAppRequest: vi.fn<Handler<'onAppRequest'>>(),
    onFollowed: vi.fn<Handler<'onFollowed'>>(),
    onEnd: vi.fn<Handler<'onEnd'>>(),
  } satisfies ChatWatchHandlers;
}

afterEach(() => clearMocks());

describe('watching a conversation through the shell', () => {
  it('asks for the place only; the shell names the window', async () => {
    const { commands } = recordCommands();
    watchChat(params, handlers());
    await settle();
    const [open] = commands;
    expect(open?.command).toBe('chat_watch_open');
    expect(open?.payload.request).toEqual({ chat, epoch: 'e1', after: 41, place: 'tab' });
    expect(open?.payload.request).not.toHaveProperty('viewer');
  });

  it('hands on every message in order and acknowledges what it handled', async () => {
    const shell = recordCommands();
    const heard = handlers();
    const watch = watchChat(params, heard);
    await settle();
    const channel = shell.channel();
    send(channel, 0, { watching: { viewer: 'main:tab' } });
    send(channel, 1, { opened: { kind: 'events', events: [], next: 42, hasLater: false } });
    send(channel, 2, { events: batch(42) });
    send(channel, 3, { appRequest: { id: 'p-1', kind: 'sessions', isWithdrawn: false } });
    send(channel, 4, { followed: { previous: chat, chat: next } });
    await settle();

    expect(heard.onWatching).toHaveBeenCalledWith('main:tab');
    expect(watch.viewer()).toBe('main:tab');
    expect(heard.onOpened).toHaveBeenCalledWith({
      kind: 'events',
      events: [],
      next: 42,
      hasLater: false,
    });
    expect(heard.onEvents).toHaveBeenCalledWith(batch(42));
    expect(heard.onAppRequest).toHaveBeenCalledWith({
      id: 'p-1',
      kind: 'sessions',
      isWithdrawn: false,
    });
    expect(heard.onFollowed).toHaveBeenCalledWith({ previous: chat, chat: next });
    expect(heard.onEnd).not.toHaveBeenCalled();
    const order = [heard.onWatching, heard.onOpened, heard.onEvents, heard.onAppRequest].map(
      (handler) => handler.mock.invocationCallOrder[0] ?? 0,
    );
    expect(order).toEqual([...order].sort((a, b) => a - b));
    const acked = shell.acks().reduce((sum: number, count) => sum + Number(count), 0);
    expect(acked).toBe(5);
    const [ack] = shell.commands.filter(({ command }) => command === 'chat_watch_ack');
    expect(ack?.payload).toEqual({ handle: 7, messages: expect.any(Number) });
  });

  it('acknowledges together what it handled while an acknowledgement was on its way', async () => {
    let release = () => {};
    const shell = recordCommands({
      acks: () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    });
    watchChat(params, handlers());
    await settle();
    const channel = shell.channel();
    send(channel, 0, { watching: { viewer: 'main:tab' } });
    await settle();
    expect(shell.acks()).toEqual([1]);
    for (let index = 1; index <= 4; index += 1) send(channel, index, { events: batch(index) });
    await settle();
    expect(shell.acks(), 'one acknowledgement at a time').toEqual([1]);
    release();
    await settle();
    expect(shell.acks()).toEqual([1, 4]);
  });

  it('acknowledges what came before the shell named the handle once it has', async () => {
    let open!: (handle: number) => void;
    const shell = recordCommands({ handle: new Promise<number>((resolve) => (open = resolve)) });
    const heard = handlers();
    watchChat(params, heard);
    await settle();
    const channel = shell.channel();
    send(channel, 0, { watching: { viewer: 'main:tab' } });
    send(channel, 1, { events: batch(42) });
    expect(heard.onEvents).toHaveBeenCalledTimes(1);
    expect(shell.acks()).toEqual([]);
    open(9);
    await settle();
    expect(shell.commands.find(({ command }) => command === 'chat_watch_ack')?.payload).toEqual({
      handle: 9,
      messages: 2,
    });
  });

  it('ends once, with the error in the contract’s shape, and hears nothing after', async () => {
    const shell = recordCommands();
    const heard = handlers();
    watchChat(params, heard);
    await settle();
    const channel = shell.channel();
    const unsupported = {
      code: 'invalid_request',
      message: 'the chat service is not supported yet',
      params: { reason: 'unsupported' },
    };
    send(channel, 0, { error: unsupported });
    send(channel, 1, { events: batch(42) });
    send(channel, 2, { error: { code: 'internal', message: 'again' } });
    await settle();
    expect(heard.onEnd).toHaveBeenCalledTimes(1);
    expect(heard.onEnd).toHaveBeenCalledWith(unsupported);
    expect(heard.onEvents).not.toHaveBeenCalled();
    expect(shell.acks()).toEqual([]);
  });

  it('ends with the shell’s refusal when it would not open the watch', async () => {
    mockIPC((command) => {
      if (command === 'chat_watch_open') {
        throw { code: 'busy', message: 'at most 64 streams of this kind can be open' };
      }
      return null;
    });
    const heard = handlers();
    watchChat(params, heard);
    await settle();
    expect(heard.onEnd).toHaveBeenCalledWith({
      code: 'busy',
      message: 'at most 64 streams of this kind can be open',
    });
  });

  it('closes once, hears nothing afterwards, and closes a watch it gave up before it opened', async () => {
    const shell = recordCommands({ handle: 12 });
    const heard = handlers();
    const watch = watchChat(params, heard);
    await settle();
    watch.close();
    watch.close();
    send(shell.channel(), 0, { watching: { viewer: 'main:tab' } });
    await settle();
    expect(heard.onWatching).not.toHaveBeenCalled();
    expect(heard.onEnd).not.toHaveBeenCalled();
    const closing = shell.commands.filter(({ command }) => command === 'chat_watch_close');
    expect(closing.map(({ payload }) => payload)).toEqual([{ handle: 12 }]);

    let open!: (handle: number) => void;
    const early = recordCommands({ handle: new Promise<number>((resolve) => (open = resolve)) });
    watchChat(params, handlers()).close();
    open(13);
    await settle();
    const closed = early.commands.filter(({ command }) => command === 'chat_watch_close');
    expect(closed.map(({ payload }) => payload)).toEqual([{ handle: 13 }]);
  });

  it('is part of the shell’s daemon client', () => {
    recordCommands();
    expect(createTauriDaemon().watchChat).toBe(watchChat);
  });
});
