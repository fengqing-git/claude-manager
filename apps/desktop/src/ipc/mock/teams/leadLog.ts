// One 監工 conversation of the preview as the daemon's log keeps it: its items, its numbered
// events and what every watcher is told of each change.
import type {
  ChatDesktop,
  ChatEvent,
  ChatEventBody,
  ChatItem,
  ChatStatus,
  QueuedMessage,
} from '@/gen/proto';
import type { ChatWatchHandlers } from '../../client';
import type { ChatRef } from '../../types';
import type { MockRuntime } from '../runtime';
import type { LeadTerminal } from './leadTerminals';

export const IDLE: ChatStatus = { state: 'idle', isLive: true, turnTokens: 0 };

export interface Conversation {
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
  /** Made once something watches or types into it. */
  terminal: LeadTerminal | null;
  /** Since when a menu has held its terminal, as the daemon tells the goal; null for none. */
  menuSince: string | null;
  /** The question card its turn waits on. */
  asking: string | null;
  /** What the desktop frame says beyond the plugin's hello. */
  desktop: Partial<ChatDesktop>;
  /** `/mcp reconnect` brought the failed server back. */
  isFigmaBack: boolean;
}

export function madeConversation(session: string, items: ChatItem[]): Conversation {
  return {
    session,
    epoch: `mock-lead-${session.slice(-4)}`,
    items,
    events: [],
    status: IDLE,
    queue: [],
    isReady: true,
    watchers: new Set(),
    terminal: null,
    menuSince: null,
    asking: null,
    desktop: {},
    isFigmaBack: false,
  };
}

export class LeadLog {
  constructor(private readonly runtime: MockRuntime) {}

  next(conversation: Conversation): number {
    return (conversation.events.at(-1)?.seq ?? 0) + 1;
  }

  emit(conversation: Conversation, body: ChatEventBody): void {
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

  add(conversation: Conversation, body: ChatItem['body']): ChatItem {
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

  change(conversation: Conversation, item: ChatItem): void {
    conversation.items = conversation.items.map((one) => (one.id === item.id ? item : one));
    this.emit(conversation, { kind: 'itemChanged', item });
  }

  setStatus(conversation: Conversation, status: ChatStatus): void {
    conversation.status = status;
    this.emit(conversation, { kind: 'statusChanged', status });
  }

  setQueue(conversation: Conversation, queue: QueuedMessage[]): void {
    conversation.queue = queue;
    this.emit(conversation, { kind: 'queueChanged', queue: structuredClone(queue) });
  }

  queued(conversation: Conversation, key: string, text: string): QueuedMessage {
    const id = `queued-${conversation.items.length}-${Math.random().toString(36).slice(2, 7)}`;
    return { id, key, text, images: [], isFailed: false };
  }
}
