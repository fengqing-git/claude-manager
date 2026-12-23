import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type ChatCalls, chatCalls } from './chat';
import type { ChatWatchHandlers } from './client';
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
    answer: { protocol: 1, minProtocol: 1, capabilities: ['terminal'] },
    result: { protocol: 1, minProtocol: 1, capabilities: ['terminal'] },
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
  addFile: {
    method: 'chat.addFile',
    params: { instance, name: 'report.pdf', data: 'JVBE' },
    answer: { id: 'f-1', path: '/home/work/.cache/cm/attachments/f-1/report.pdf' },
    result: { id: 'f-1', path: '/home/work/.cache/cm/attachments/f-1/report.pdf' },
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
  sendState: {
    method: 'chat.sendState',
    params: { chat, key: 'k-1' },
    answer: { state: 'waiting', epoch: 'e-1' },
    result: { state: 'waiting', epoch: 'e-1' },
  },
  subSessionModels: {
    method: 'chat.subSessionModels',
    params: { chat },
    answer: { open: 9, others: 7 },
    result: { open: 9, others: 7 },
  },
  switchSubSessions: {
    method: 'chat.switchSubSessions',
    params: { chat },
    answer: { sessions: [{ session: 's-1', title: 'Docs', outcome: 'waiting' }] },
    result: { sessions: [{ session: 's-1', title: 'Docs', outcome: 'waiting' }] },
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
});
