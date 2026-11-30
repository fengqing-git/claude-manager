// The 監工 main conversations on the daemon's chat engine (docs/role-teams.md, 協作頁怎麼看): a
// goal's `chat` is watched with `chat.watch` and talked to with `chat.command`, the same session
// on whichever lead runs it. A message gets a reply streamed a few words at a time. As the
// daemon does, a message waits in the conversation's queue while a turn runs, and a new goal's
// first message waits there (key `lead-…`) until its Claude Code said hello, which the desktop
// frame shows as the plugin's version. Each runs in a terminal of its own, where a menu turns
// messages away until it closes (`leadMenus.ts`); a message that tells 監工 to ask something gets
// a question card (AskUserQuestion), and the turn waits on it.
import type { CardAnswer, ChatDesktopCommand, ChatItem } from '@/gen/proto';
import type {
  ChatWatch,
  ChatWatchHandlers,
  HeldTerminalSession,
  TerminalHandlers,
} from '../../client';
import { apiError, DaemonError } from '../../errors';
import type { MethodName } from '../../methods';
import type { ChatCommand, ChatRef, WatchChatParams } from '../../types';
import type { MockRuntime } from '../runtime';
import { rankFiles } from '../scripts/chatFiles';
import { askAnswered, askCard, isAskRequest } from './leadDesktop';
import { type Conversation, IDLE, LeadLog, madeConversation } from './leadLog';
import { LeadMenus } from './leadMenus';
import { LEAD_SESSIONS, leadItems, leadReply } from './leadScripts';
import { leadHostOf } from './leadTerminals';
import { goalIds } from './samples';

type AnyHandler = (params: unknown) => unknown;

const WORD_MS = 90;
/** How long a new goal's Claude Code takes to start: long enough to see in the preview. */
const START_MS = { live: 2500, quiet: 400 } as const;

/** `?leadMenu`: the preview opens on the owner's report, a lead held by `/mcp`'s menu. */
function leadMenuFromUrl(): boolean {
  if (typeof window === 'undefined') return false;
  return new URLSearchParams(window.location.search).has('leadMenu');
}

export class MockLeadChats {
  private readonly conversations = new Map<string, Conversation>();
  /** A test's hold on new goals' start, and the conversations it holds. */
  private isHolding = false;
  private readonly held = new Set<Conversation>();
  private readonly log: LeadLog;
  private readonly menus: LeadMenus;

  constructor(private readonly runtime: MockRuntime) {
    this.log = new LeadLog(runtime);
    this.menus = new LeadMenus(runtime, this.log, (conversation) => this.sendNext(conversation));
    const now = runtime.now();
    for (const [goal, session] of Object.entries(LEAD_SESSIONS)) {
      this.conversations.set(
        session,
        madeConversation(session, leadItems(goal, now, this.runtime.options.live)),
      );
    }
    const held = LEAD_SESSIONS[goalIds.scroll];
    if (leadMenuFromUrl() && held) this.holdInMenu(held);
  }

  private find(session: string): Conversation | undefined {
    return this.conversations.get(session.toLowerCase());
  }

  /** The chat host its terminal runs in, as `TeamGoal.host` names it. */
  hostOf(session: string): string | undefined {
    return this.find(session) ? leadHostOf(session) : undefined;
  }

  /** Since when a menu has held the conversation's terminal, for its goal's `menuSince`. */
  menuSinceOf(session: string): string | undefined {
    return this.find(session)?.menuSince ?? undefined;
  }

  /** Whether a menu or dialog holds the conversation's terminal now. */
  isTerminalHeld(session: string): boolean {
    return this.find(session)?.terminal?.isHeld() === true;
  }

  /** Hears whenever a menu starts or stops holding a conversation's terminal. */
  onMenuChange(listener: (session: string) => void): () => void {
    return this.menus.onChange(listener);
  }

  /** `chatHost.attach` of a lead's terminal; null for a host of no lead's. */
  attachTerminal(host: string, handlers: TerminalHandlers): HeldTerminalSession | null {
    return this.menus.attach(this.conversations.values(), host, handlers);
  }

  /** The owner's report: `/mcp`'s menu holds the terminal since `minutesAgo` minutes. */
  holdInMenu(session: string, minutesAgo = 4): void {
    const conversation = this.find(session);
    if (conversation) this.menus.hold(conversation, minutesAgo);
  }

  /**
   * A goal just started with `text`: its first message waits in the queue, as the daemon's own
   * send, until the lead's Claude Code is up; then it goes in and 監工 answers.
   */
  start(session: string, text: string): void {
    const conversation = madeConversation(session, []);
    conversation.isReady = false;
    conversation.queue = [this.log.queued(conversation, `lead-${session.slice(-8)}`, text)];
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
      watcher.handlers.onDesktop?.(this.menus.frame(conversation, watcher.chat));
    }
    this.sendNext(conversation);
  }

  /** The queue's head goes in when nothing holds it back; a failed one waits to be sent. */
  private sendNext(conversation: Conversation): void {
    if (!conversation.isReady || conversation.status.state !== 'idle') return;
    const [next, ...rest] = conversation.queue;
    if (!next || next.isFailed) return;
    this.log.setQueue(conversation, rest);
    this.say(conversation, next.text, true);
  }

  isLead(chat: ChatRef | undefined): boolean {
    return chat !== undefined && this.find(chat.session) !== undefined;
  }

  watch(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch | null {
    const conversation = this.find(params.chat.session);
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
          next: this.log.next(conversation),
          hasLater: false,
        });
      } else {
        handlers.onOpened({
          kind: 'snapshot',
          chat: params.chat,
          epoch: conversation.epoch,
          next: this.log.next(conversation),
          title: '',
          cwd: '',
          status: conversation.status,
          controls: { modes: [], models: [], efforts: [] },
          queue: structuredClone(conversation.queue),
          items: structuredClone(conversation.items),
        });
      }
      if (conversation.isReady) handlers.onDesktop?.(this.menus.frame(conversation, params.chat));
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
    const own = (params: unknown) => this.find((params as { chat?: ChatRef }).chat?.session ?? '');
    return {
      'chat.command': (params) => {
        const conversation = own(params);
        if (!conversation) return passOn('chat.command', params);
        return this.command(conversation, params as ChatCommand);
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
      'chat.desktopCommand': (params) => {
        const conversation = own(params);
        if (!conversation) return passOn('chat.desktopCommand', params);
        return this.menus.command(params as ChatDesktopCommand, conversation);
      },
      'chat.seen': (params) => (own(params) ? null : passOn('chat.seen', params)),
      'chat.items': (params) => (own(params) ? { items: [] } : passOn('chat.items', params)),
    };
  }

  private command(conversation: Conversation, { action, key }: ChatCommand) {
    switch (action.kind) {
      case 'send': {
        // Commands are typed into the terminal, as the daemon types them.
        if (action.text.startsWith('/')) {
          this.menus.type(conversation, action.text);
          return { outcome: 'done' };
        }
        const isHeld =
          !conversation.isReady ||
          conversation.status.state !== 'idle' ||
          conversation.queue.length > 0;
        if (isHeld) {
          const entry = this.log.queued(conversation, key, action.text);
          this.log.setQueue(conversation, [...conversation.queue, entry]);
          return { outcome: 'queued', position: conversation.queue.length };
        }
        if (conversation.terminal?.isHeld()) this.menus.turnAway(conversation, action.text);
        else this.say(conversation, action.text);
        return { outcome: 'done' };
      }
      case 'answer':
        this.answer(conversation, action.card, action.answer);
        return { outcome: 'done' };
      case 'unqueue': {
        const entry = conversation.queue.find((one) => one.id === action.entry);
        if (!entry) {
          throw new DaemonError(
            apiError('invalid_request', 'no such entry in the queue', { reason: 'noEntry' }),
          );
        }
        this.log.setQueue(
          conversation,
          conversation.queue.filter((one) => one.id !== action.entry),
        );
        return action.isBackToBox
          ? { outcome: 'withdrawn', text: entry.text, images: [] }
          : { outcome: 'done' };
      }
      case 'stop':
        this.log.setStatus(conversation, IDLE);
        this.sendNext(conversation);
        return { outcome: 'done' };
      default:
        throw new DaemonError(
          apiError('invalid_request', 'not in this conversation', { reason: 'unsupported' }),
        );
    }
  }

  /** The person's message, then 監工's reply coming a few words at a time. */
  private say(conversation: Conversation, text: string, fromQueue = false): void {
    this.log.add(conversation, { kind: 'user', text, images: [], fromQueue });
    this.log.setStatus(conversation, {
      state: 'replying',
      isLive: true,
      turnStartedAt: this.runtime.timestamp(),
      turnTokens: 0,
    });
    if (!isAskRequest(text)) {
      this.reply(conversation, leadReply(text));
      return;
    }
    // AskUserQuestion: the turn waits on the card until the person answers it.
    this.runtime.schedule(600, () => {
      const card = this.log.add(conversation, askCard());
      conversation.asking = card.id;
      this.log.setStatus(conversation, {
        ...conversation.status,
        state: 'needsAnswer',
        need: { kind: 'questions', count: 1 },
        turnTokens: 420,
      });
    });
  }

  /** The person answered the card the turn waits on: 監工 goes on with it. */
  private answer(conversation: Conversation, card: string, given: CardAnswer): void {
    const item = conversation.items.find((one) => one.id === card);
    if (!item || conversation.asking !== card || item.body.kind !== 'card') {
      throw new DaemonError(apiError('not_found', 'no such card'));
    }
    conversation.asking = null;
    const at = this.runtime.timestamp();
    this.log.change(conversation, {
      ...item,
      body: { ...item.body, state: { state: 'answered', answer: given, by: 'desktop', at } },
    });
    const { need: _answered, ...status } = conversation.status;
    this.log.setStatus(conversation, { ...status, state: 'replying' });
    const first = given.kind === 'question' ? given.answers[0] : undefined;
    this.reply(conversation, askAnswered(first?.labels[0] ?? first?.other ?? '—'));
  }

  /** 監工's words, a few at a time, and the turn's end. */
  private reply(conversation: Conversation, text: string): void {
    const words = text.match(/.{1,6}/gsu) ?? [];
    const said = this.log.add(conversation, { kind: 'assistant', text: '', isStreaming: true });
    let written = '';
    words.forEach((piece, index) => {
      this.runtime.schedule(600 + index * WORD_MS, () => {
        if (conversation.status.state !== 'replying') return;
        written += piece;
        this.log.emit(conversation, { kind: 'textAppended', id: said.id, text: piece });
      });
    });
    this.runtime.schedule(700 + words.length * WORD_MS, () => {
      const settled: ChatItem = {
        ...said,
        body: { kind: 'assistant', text: written, isStreaming: false },
      };
      this.log.change(conversation, settled);
      this.log.add(conversation, {
        kind: 'turnEnd',
        reason: 'done',
        files: [],
        durationMs: 700 + words.length * WORD_MS,
        tokens: { input: 1800, output: written.length * 2, cacheRead: 52_000, cacheWrite: 900 },
      });
      this.log.setStatus(conversation, IDLE);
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
