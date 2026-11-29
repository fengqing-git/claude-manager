// Conversations taken up again on the background service's engine, as `?chatEngine=on` turns
// it on and `?resumedChat=past` lets it take them up: `chat.start` with `resume` goes through,
// the tab's watch opens on a snapshot that holds nothing yet, and the past comes a page at a
// time from `chat.items`, as the record's own items, after a moment. `reading` keeps the record
// being read; `failed` refuses the first page, as an unreadable record would. The rest of
// `chat.*` stays unsupported (`index.ts`).
import type { ChatItem, ItemBody } from '@/gen/proto';
import type { ChatWatch, ChatWatchHandlers } from '../client';
import { apiError, DaemonError } from '../errors';
import type { MethodName } from '../methods';
import type { ChatItemsPage, ChatRef, StartChat, WatchChatParams } from '../types';
import type { MockRuntime } from './runtime';

export type MockResumedChat = 'off' | 'past' | 'reading' | 'failed';

const SCENARIOS: readonly MockResumedChat[] = ['off', 'past', 'reading', 'failed'];
/** How long the record takes to read: long enough to see it being read. */
const READ_MS = 1200;
/** How long `reading` keeps it being read. */
const STILL_READING_MS = 10 * 60_000;
const NEWEST = 'hn';
const OLDER = 'hb.u-1';

type AnyHandler = (params: unknown) => unknown;

/** Starts `claude` taking `session` up in the tab's `host`, as the service does on `chat.start`. */
export type StartTerminal = (host: string, instance: string, cwd: string, session: string) => void;

export function resumedChatFromUrl(): MockResumedChat {
  if (typeof window === 'undefined') return 'off';
  const value = new URLSearchParams(window.location.search).get('resumedChat');
  return SCENARIOS.find((scenario) => scenario === value) ?? 'off';
}

const said = (text: string): ItemBody => ({ kind: 'user', text, images: [], fromQueue: false });
const answered = (text: string): ItemBody => ({ kind: 'assistant', text, isStreaming: false });

/** A record's item: its id by kind and place, its order where its line starts. */
function recorded(at: number, kind: string, body: ItemBody): ChatItem {
  return {
    id: `${kind}-${at}`,
    order: 480_000_000 + at * 1024,
    at: new Date(Date.now() - 2 * 86_400_000 + at * 60_000).toISOString(),
    body,
  };
}

const OLDER_PAGE: ChatItem[] = [
  recorded(1, 'u', said('登入後過一陣子就被登出，幫我查一下原因')),
  recorded(
    2,
    'a',
    answered('找到了：**token 到期前沒有更新**，到期後第一個請求才發現，所以被登出。'),
  ),
];

const NEWEST_PAGE: ChatItem[] = [
  recorded(3, 'u', said('好，直接修，順便補測試')),
  recorded(4, 'c', {
    kind: 'tool',
    call: 'h-edit',
    name: 'Edit',
    category: 'edit',
    group: 'h-edit',
    target: 'src/auth.rs',
    state: 'done',
    isBlocked: false,
    input: { file_path: '/Users/me/project/src/auth.rs' },
    output: 'Updated',
  }),
  recorded(
    5,
    'a',
    answered(
      '改好了：到期前 60 秒先更新 token，並補上兩個測試：\n\n- 快到期時會先更新\n- 更新失敗時照舊登出',
    ),
  ),
  recorded(6, 'u', said('跑一下全部的測試')),
];

export class MockResumedChats {
  private failures = 0;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly scenario: MockResumedChat,
    private readonly startTerminal: StartTerminal,
  ) {}

  private page(cursor: string): ChatItemsPage {
    if (cursor === NEWEST) return { items: NEWEST_PAGE, earlier: OLDER };
    if (cursor === OLDER) return { items: OLDER_PAGE };
    throw new DaemonError(apiError('invalid_request', 'the cursor is no longer good'));
  }

  /** `base`'s handlers, with a conversation taken up again going on here. */
  handlers(base: Partial<Record<MethodName, AnyHandler>>): Partial<Record<MethodName, AnyHandler>> {
    if (this.scenario === 'off') return {};
    const call = (method: MethodName, params: unknown) => {
      const handler = base[method];
      if (!handler) throw new DaemonError({ code: 'invalid_request', message: method });
      return handler(params);
    };
    return {
      'chat.start': (params) => {
        const start = params as StartChat;
        if (!start.resume || start.resume.isFork) return call('chat.start', params);
        const chat: ChatRef = { instance: start.instance, session: start.resume.session };
        if (start.host) this.startTerminal(start.host, start.instance, start.folder, chat.session);
        return { chat, ...(start.host ? { host: start.host } : {}) };
      },
      'chat.items': async (params) => {
        const { cursor } = params as { cursor: string };
        await this.runtime.sleep(this.scenario === 'reading' ? STILL_READING_MS : READ_MS);
        if (this.scenario === 'failed' && this.failures === 0) {
          this.failures += 1;
          throw new DaemonError(apiError('internal', 'the record could not be read'));
        }
        return this.page(cursor);
      },
      'chat.ask': () => ({ replies: [] }),
      'chat.seen': () => null,
    };
  }

  /** The tab's watch of a conversation it took up: a snapshot of nothing yet, then quiet. */
  watch(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch | null {
    if (this.scenario === 'off') return null;
    let isOver = false;
    const cancel = this.runtime.schedule(this.runtime.options.latency, () => {
      if (isOver) return;
      handlers.onWatching?.('main:tab');
      handlers.onOpened({
        kind: 'snapshot',
        chat: params.chat,
        epoch: 'mock-resumed',
        next: 1,
        title: '',
        cwd: '',
        status: { state: 'idle', isLive: true, turnTokens: 0 },
        controls: {
          mode: 'default',
          modes: ['default', 'acceptEdits', 'plan', 'auto'],
          models: [],
          efforts: [],
        },
        queue: [],
        items: [],
        earlier: NEWEST,
      });
    });
    return {
      viewer: () => 'main:tab',
      close() {
        isOver = true;
        cancel();
      },
    };
  }
}
