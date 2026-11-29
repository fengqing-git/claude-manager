import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type ChatCalls, chatCalls, engineRefusalOf, isChatUnsupported } from './chat';
import type { ChatWatchHandlers } from './client';
import { DaemonError } from './errors';
import { createMockConnection } from './mock';
import { createTauriDaemon } from './tauri/daemon';
import type { ChatDesktop, ChatRef } from './types';

const instance = '0194e3a0-0000-7000-8000-000000000001';
const chat: ChatRef = { instance, session: '33333333-2222-4333-8444-555555555555' };

/** Each function, the method it calls, what it sends and what the daemon answers. */
const calls: {
  [F in Exclude<keyof ChatCalls, 'watch'>]: {
    method: string;
    params: Parameters<ChatCalls[F]>[0];
    answer: unknown;
    result: Awaited<ReturnType<ChatCalls[F]>>;
  };
} = {
  hello: {
    method: 'chat.hello',
    params: { protocol: 1, capabilities: ['terminal', 'images'] },
    answer: { protocol: 1, minProtocol: 1, capabilities: ['terminal'], engine: { isOn: true } },
    result: { protocol: 1, minProtocol: 1, capabilities: ['terminal'], engine: { isOn: true } },
  },
  list: {
    method: 'chat.list',
    params: { instance, limit: 50 },
    answer: { live: [], recent: [], cursor: 'r2' },
    result: { live: [], recent: [], cursor: 'r2' },
  },
  items: {
    method: 'chat.items',
    params: { chat, cursor: 'o5' },
    answer: { items: [], earlier: 'h3' },
    result: { items: [], earlier: 'h3' },
  },
  itemText: {
    method: 'chat.itemText',
    params: { chat, item: 'a-1', offset: 0 },
    answer: { text: 'all of it', next: 262_144 },
    result: { text: 'all of it', next: 262_144 },
  },
  image: {
    method: 'chat.image',
    params: { chat, image: 'img-1', offset: 0 },
    answer: { mediaType: 'image/png', data: 'iVBO' },
    result: { mediaType: 'image/png', data: 'iVBO' },
  },
  addImage: {
    method: 'chat.addImage',
    params: { instance, data: 'iVBO' },
    answer: { id: 'i-1', image: { id: 'i-1', mediaType: 'image/png', bytes: 3 } },
    result: { id: 'i-1', image: { id: 'i-1', mediaType: 'image/png', bytes: 3 } },
  },
  start: {
    method: 'chat.start',
    params: { instance, folder: '/Users/me/app', key: 's-1', host: 'h1' },
    answer: { chat, host: 'h1' },
    result: { chat, host: 'h1' },
  },
  command: {
    method: 'chat.command',
    params: { chat, key: 'k-1', action: { kind: 'stop' }, viewer: 'main:tab' },
    answer: { outcome: 'done' },
    result: { outcome: 'done' },
  },
  seen: { method: 'chat.seen', params: { chat }, answer: null, result: undefined },
  desktop: {
    method: 'chat.desktop',
    params: { chat },
    answer: { chat, plan: [] },
    result: { chat, plan: [] } as unknown as ChatDesktop,
  },
  desktopCommand: {
    method: 'chat.desktopCommand',
    params: { chat, key: 'd-1', action: { kind: 'refresh', what: 'usage' } },
    answer: null,
    result: undefined,
  },
  ask: {
    method: 'chat.ask',
    params: { chat, question: { type: 'repo_info' } },
    answer: { replies: [{ type: 'repo_info', isRepo: true }] },
    result: { replies: [{ type: 'repo_info', isRepo: true }] },
  },
};

afterEach(() => clearMocks());

describe('the chat calls', () => {
  it('send each request through the shell as it is and hand back the answer', async () => {
    const sent: unknown[] = [];
    mockIPC((command, payload) => {
      if (command === 'connection_state') return { state: 'connected' };
      if (command !== 'rpc') return null;
      const { method, params } = payload as { method: string; params: unknown };
      sent.push({ method, params });
      return Object.values(calls).find((call) => call.method === method)?.answer ?? null;
    });
    const chats = chatCalls(createTauriDaemon());
    for (const [name, call] of Object.entries(calls)) {
      const send = chats[name as keyof typeof calls] as (params: unknown) => Promise<unknown>;
      expect(await send(call.params), name).toEqual(call.result);
    }
    expect(sent).toEqual(Object.values(calls).map(({ method, params }) => ({ method, params })));
  });

  it('watch through the client’s own stream', () => {
    const watch = { viewer: () => null, close: vi.fn() };
    const client = { watchChat: vi.fn(() => watch) };
    const chats = chatCalls(client as unknown as Parameters<typeof chatCalls>[0]);
    const handlers: ChatWatchHandlers = { onOpened: vi.fn(), onEvents: vi.fn(), onEnd: vi.fn() };
    const params = { chat, place: 'preview' as const };
    expect(chats.watch(params, handlers)).toBe(watch);
    expect(client.watchChat).toHaveBeenCalledWith(params, handlers);
  });

  it('tell a background service without the chat service from other failures', () => {
    const unsupported = {
      code: 'invalid_request' as const,
      message: 'the chat service is not supported yet',
      params: { reason: 'unsupported' },
    };
    expect(isChatUnsupported(new DaemonError(unsupported))).toBe(true);
    expect(isChatUnsupported(unsupported)).toBe(true);
    expect(isChatUnsupported({ code: 'invalid_request', message: 'bad key' })).toBe(false);
    expect(isChatUnsupported({ code: 'not_found', message: 'gone' })).toBe(false);
    expect(isChatUnsupported(new Error('boom'))).toBe(false);
  });
});

describe('the chat calls in the mock', () => {
  const connect = () => chatCalls(createMockConnection({ live: false, latency: 0 }).client);

  it('say new tabs run on the app’s own engine', async () => {
    const answer = await connect().hello({ protocol: 1, capabilities: ['terminal'] });
    expect(answer.engine).toEqual({ isOn: false });
    expect(answer.protocol).toBe(1);
  });

  it('turn every other request away as unsupported', async () => {
    const chats = connect();
    for (const [name, call] of Object.entries(calls)) {
      if (name === 'hello') continue;
      const send = chats[name as keyof typeof calls] as (params: unknown) => Promise<unknown>;
      const failure = await send(call.params).then(
        () => null,
        (error: unknown) => error,
      );
      expect(isChatUnsupported(failure), name).toBe(true);
    }
  });

  it('end a watch as unsupported, unless it was closed first', async () => {
    const chats = connect();
    const ended = vi.fn();
    const watch = chats.watch(
      { chat, place: 'tab' },
      { onOpened: vi.fn(), onEvents: vi.fn(), onEnd: ended },
    );
    expect(watch.viewer()).toBeNull();
    await vi.waitFor(() => expect(ended).toHaveBeenCalledTimes(1));
    expect(isChatUnsupported(ended.mock.calls[0]?.[0])).toBe(true);

    const quiet = vi.fn();
    chats
      .watch({ chat, place: 'tab' }, { onOpened: vi.fn(), onEvents: vi.fn(), onEnd: quiet })
      .close();
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(quiet).not.toHaveBeenCalled();
  });

  it('keep the chat engine preference, leaving it out while it is auto', async () => {
    const { client } = createMockConnection({ live: false, latency: 0 });
    expect(await client.call('prefs.get', null)).not.toHaveProperty('chatEngine');
    const chosen = await client.call('prefs.update', { chatEngine: 'daemon' });
    expect(chosen.chatEngine).toBe('daemon');
    const kept = await client.call('prefs.update', { menuBar: false });
    expect(kept.chatEngine).toBe('daemon');
    const automatic = await client.call('prefs.update', { chatEngine: 'auto' });
    expect(automatic).not.toHaveProperty('chatEngine');
  });
});

describe('a `chat.start` refused with the new engine off', () => {
  const refused = (reason: string) => ({
    code: 'invalid_request' as const,
    message: 'the new engine is off',
    params: { reason },
  });

  it('says whether the person’s choice or the build, or the server, turned it off', () => {
    expect(engineRefusalOf(new DaemonError(refused('engineOff')))).toBe('engineOff');
    expect(engineRefusalOf(refused('enginePaused'))).toBe('enginePaused');
    expect(engineRefusalOf(refused('unsupported'))).toBeNull();
    expect(engineRefusalOf({ code: 'busy', message: 'x', params: { reason: 'engineOff' } })).toBe(
      null,
    );
    expect(engineRefusalOf(new Error('boom'))).toBeNull();
  });

  it('counts as something the background service does not take, as `unsupported` does', () => {
    expect(isChatUnsupported(new DaemonError(refused('engineOff')))).toBe(true);
    expect(isChatUnsupported(refused('enginePaused'))).toBe(true);
    expect(isChatUnsupported(refused('otherChat'))).toBe(false);
  });
});
