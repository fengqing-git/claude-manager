// The 監工 main conversations on the daemon's chat engine (docs/role-teams.md, 協作頁怎麼看): a
// goal's `chat` is watched with `chat.watch` and talked to with `chat.command`, the same session
// on whichever lead runs it. A message gets a reply streamed a few words at a time. As the
// daemon does, a message waits in the conversation's queue while a turn runs, and a new goal's
// first message waits there (key `lead-…`) until its Claude Code said hello, which the desktop
// frame shows as the plugin's version.
import type {
  ChatDesktop,
  ChatEvent,
  ChatEventBody,
  ChatItem,
  ChatStatus,
  QueuedMessage,
} from '@/gen/proto';
import type { ChatWatch, ChatWatchHandlers } from '../../client';
import { apiError, DaemonError } from '../../errors';
import type { MethodName } from '../../methods';
import type { ChatCommand, ChatRef, WatchChatParams } from '../../types';
import type { MockRuntime } from '../runtime';
import { rankFiles } from '../scripts/chatFiles';
import { LEAD_SESSIONS, leadItems, leadReply } from './leadScripts';

type AnyHandler = (params: unknown) => unknown;

const IDLE: ChatStatus = { state: 'idle', isLive: true, turnTokens: 0 };
const WORD_MS = 90;
/** How long a new goal's Claude Code takes to start: long enough to see in the preview. */
const START_MS = { live: 2500, quiet: 400 } as const;

interface Conversation {
  session: string;
  epoch: string;
  items: ChatItem[];
  events: ChatEvent[];
  status: ChatStatus;
  /** What waits for the turn to end, or for Claude Code to start. */
  queue: QueuedMessage[];
  /** Its Claude Code said hello: messages go in. */
  isReady: boolean;
  watchers: Set<{ chat: ChatRef; handlers: ChatWatchHandlers }>;
}

/** The desktop frame of a conversation whose plugin said hello (its version named). */
function readyFrame(chat: ChatRef): ChatDesktop {
  return {
    chat,
    org: { usesPluginDir: true, pluginVersion: '0.1.3', tier: 'user', hasSkippedPrompt: false },
    plan: [],
    commands: [],
    modes: {
      isSwitchingFast: false,
      outputStyles: [],
      isStyleListComplete: false,
      isStyleLocked: false,
      isSwitchingStyle: false,
    },
    ultracode: { isOn: false, isSwitching: false, unanswered: 0 },
    streamChars: 0,
    tasks: [],
  };
}

export class MockLeadChats {
  private readonly conversations = new Map<string, Conversation>();
  /** A test's hold on new goals' start, and the conversations it holds. */
  private isHolding = false;
  private readonly held = new Set<Conversation>();

  constructor(private readonly runtime: MockRuntime) {
    const now = runtime.now();
    for (const [goal, session] of Object.entries(LEAD_SESSIONS)) {
      this.conversations.set(
        session,
        this.made(session, leadItems(goal, now, this.runtime.options.live)),
      );
    }
  }

  private made(session: string, items: ChatItem[]): Conversation {
    return {
      session,
      epoch: `mock-lead-${session.slice(-4)}`,
      items,
      events: [],
      status: IDLE,
      queue: [],
      isReady: true,
      watchers: new Set(),
    };
  }

  /**
   * A goal just started with `text`: its first message waits in the queue, as the daemon's own
   * send, until the lead's Claude Code is up; then it goes in and 監工 answers.
   */
  start(session: string, text: string): void {
    const conversation = this.made(session, []);
    conversation.isReady = false;
    conversation.queue = [this.queued(conversation, `lead-${session.slice(-8)}`, text)];
    this.conversations.set(session, conversation);
    if (this.isHolding) {
      this.held.add(conversation);
      return;
    }
    const wait = this.runtime.options.live ? START_MS.live : START_MS.quiet;
    this.runtime.schedule(wait, () => this.becomeReady(conversation));
  }

  /** New goals' Claude Code stays starting while held; letting go starts the held ones. */
  holdStarts(isHeld: boolean): void {
    this.isHolding = isHeld;
    if (isHeld) return;
    for (const conversation of this.held) this.becomeReady(conversation);
    this.held.clear();
  }

  /** Its Claude Code said hello: watchers get the desktop frame, and what waited goes in. */
  becomeReady(conversation: Conversation): void {
    conversation.isReady = true;
    for (const watcher of conversation.watchers) {
      watcher.handlers.onDesktop?.(readyFrame(watcher.chat));
    }
    this.sendNext(conversation);
  }

  private queued(conversation: Conversation, key: string, text: string): QueuedMessage {
    const id = `queued-${conversation.items.length}-${Math.random().toString(36).slice(2, 7)}`;
    return { id, key, text, images: [], isFailed: false };
  }

  /** The queue's head goes in when nothing holds it back. */
  private sendNext(conversation: Conversation): void {
    if (!conversation.isReady || conversation.status.state === 'replying') return;
    const [next, ...rest] = conversation.queue;
    if (!next) return;
    conversation.queue = rest;
    this.emit(conversation, { kind: 'queueChanged', queue: structuredClone(rest) });
    this.say(conversation, next.text, true);
  }

  isLead(chat: ChatRef | undefined): boolean {
    return chat !== undefined && this.conversations.has(chat.session.toLowerCase());
  }

  watch(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch | null {
    const conversation = this.conversations.get(params.chat.session.toLowerCase());
    if (!conversation) return null;
    const watcher = { chat: params.chat, handlers };
    let isOver = false;
    const cancel = this.runtime.schedule(this.runtime.options.latency, () => {
      if (isOver) return;
      handlers.onWatching?.('main:team');
      const after = params.epoch === conversation.epoch ? params.after : undefined;
      if (after !== undefined && after !== null) {
        const events = conversation.events.filter((event) => event.seq > after);
        handlers.onOpened({
          kind: 'events',
          events,
          next: this.next(conversation),
          hasLater: false,
        });
      } else {
        handlers.onOpened({
          kind: 'snapshot',
          chat: params.chat,
          epoch: conversation.epoch,
          next: this.next(conversation),
          title: '',
          cwd: '',
          status: conversation.status,
          controls: { modes: [], models: [], efforts: [] },
          queue: structuredClone(conversation.queue),
          items: structuredClone(conversation.items),
        });
      }
      if (conversation.isReady) handlers.onDesktop?.(readyFrame(params.chat));
      conversation.watchers.add(watcher);
    });
    return {
      viewer: () => 'main:team',
      close() {
        isOver = true;
        cancel();
        conversation.watchers.delete(watcher);
      },
    };
  }

  handlers(base: Partial<Record<MethodName, AnyHandler>>): Partial<Record<MethodName, AnyHandler>> {
    const passOn = (method: MethodName, params: unknown) => {
      const handler = base[method];
      if (!handler) throw new DaemonError(apiError('invalid_request', method));
      return handler(params);
    };
    const own = (params: unknown) =>
      this.conversations.get(((params as { chat?: ChatRef }).chat?.session ?? '').toLowerCase());
    return {
      'chat.command': (params) => {
        const conversation = own(params);
        if (!conversation) return passOn('chat.command', params);
        const { action, key } = params as ChatCommand;
        if (action.kind === 'send') {
          const isHeld =
            !conversation.isReady ||
            conversation.status.state === 'replying' ||
            conversation.queue.length > 0;
          if (isHeld) {
            conversation.queue = [
              ...conversation.queue,
              this.queued(conversation, key, action.text),
            ];
            this.emit(conversation, {
              kind: 'queueChanged',
              queue: structuredClone(conversation.queue),
            });
            return { outcome: 'queued', position: conversation.queue.length };
          }
          this.say(conversation, action.text);
          return { outcome: 'done' };
        }
        if (action.kind === 'unqueue') {
          const entry = conversation.queue.find((one) => one.id === action.entry);
          if (!entry) {
            throw new DaemonError(
              apiError('invalid_request', 'no such entry in the queue', { reason: 'noEntry' }),
            );
          }
          conversation.queue = conversation.queue.filter((one) => one.id !== action.entry);
          this.emit(conversation, {
            kind: 'queueChanged',
            queue: structuredClone(conversation.queue),
          });
          return action.isBackToBox
            ? { outcome: 'withdrawn', text: entry.text, images: [] }
            : { outcome: 'done' };
        }
        if (action.kind === 'stop') {
          this.setStatus(conversation, IDLE);
          this.sendNext(conversation);
          return { outcome: 'done' };
        }
        throw new DaemonError(
          apiError('invalid_request', 'not in this conversation', { reason: 'unsupported' }),
        );
      },
      // The lead's bridge lists its folder for `@`, as an account chat's does.
      'chat.ask': (params) => {
        if (!own(params)) return passOn('chat.ask', params);
        const { question } = params as { question: { type?: unknown; query?: unknown } };
        if (question.type !== 'list_files') {
          throw new DaemonError(
            apiError('invalid_request', 'not in this conversation', { reason: 'unsupported' }),
          );
        }
        const query = typeof question.query === 'string' ? question.query.slice(0, 200) : '';
        return { replies: [{ type: 'files', entries: rankFiles(query, 24), isPartial: false }] };
      },
      'chat.seen': (params) => (own(params) ? null : passOn('chat.seen', params)),
      'chat.items': (params) => (own(params) ? { items: [] } : passOn('chat.items', params)),
    };
  }

  private next(conversation: Conversation): number {
    return (conversation.events.at(-1)?.seq ?? 0) + 1;
  }

  private emit(conversation: Conversation, body: ChatEventBody): void {
    const event: ChatEvent = {
      seq: this.next(conversation),
      at: this.runtime.timestamp(),
      body: structuredClone(body),
    };
    conversation.events.push(event);
    if (conversation.events.length > 500) conversation.events.shift();
    for (const watcher of conversation.watchers) {
      watcher.handlers.onEvents({
        chat: watcher.chat,
        epoch: conversation.epoch,
        events: [event],
        next: this.next(conversation),
      });
    }
  }

  private add(conversation: Conversation, body: ChatItem['body']): ChatItem {
    const item: ChatItem = {
      id: `lead-new-${conversation.items.length}-${Math.random().toString(36).slice(2, 7)}`,
      order: (conversation.items.at(-1)?.order ?? 0) + 1,
      at: this.runtime.timestamp(),
      body,
    };
    conversation.items.push(item);
    this.emit(conversation, { kind: 'itemAdded', item });
    return item;
  }

  private setStatus(conversation: Conversation, status: ChatStatus): void {
    conversation.status = status;
    this.emit(conversation, { kind: 'statusChanged', status });
  }

  /** The person's message, then 監工's reply coming a few words at a time. */
  private say(conversation: Conversation, text: string, fromQueue = false): void {
    this.add(conversation, { kind: 'user', text, images: [], fromQueue });
    this.setStatus(conversation, {
      state: 'replying',
      isLive: true,
      turnStartedAt: this.runtime.timestamp(),
      turnTokens: 0,
    });
    const words = leadReply(text).match(/.{1,6}/gsu) ?? [];
    const reply = this.add(conversation, { kind: 'assistant', text: '', isStreaming: true });
    let written = '';
    words.forEach((piece, index) => {
      this.runtime.schedule(600 + index * WORD_MS, () => {
        if (conversation.status.state !== 'replying') return;
        written += piece;
        this.emit(conversation, { kind: 'textAppended', id: reply.id, text: piece });
      });
    });
    this.runtime.schedule(700 + words.length * WORD_MS, () => {
      const settled: ChatItem = {
        ...reply,
        body: { kind: 'assistant', text: written, isStreaming: false },
      };
      conversation.items = conversation.items.map((item) =>
        item.id === reply.id ? settled : item,
      );
      this.emit(conversation, { kind: 'itemChanged', item: settled });
      this.add(conversation, {
        kind: 'turnEnd',
        reason: 'done',
        files: [],
        durationMs: 700 + words.length * WORD_MS,
        tokens: { input: 1800, output: written.length * 2, cacheRead: 52_000, cacheWrite: 900 },
      });
      this.setStatus(conversation, IDLE);
      this.sendNext(conversation);
    });
  }
}

const kept = new WeakMap<MockRuntime, MockLeadChats>();

export function leadChatsOf(runtime: MockRuntime): MockLeadChats {
  let chats = kept.get(runtime);
  if (!chats) {
    chats = new MockLeadChats(runtime);
    kept.set(runtime, chats);
  }
  return chats;
}
