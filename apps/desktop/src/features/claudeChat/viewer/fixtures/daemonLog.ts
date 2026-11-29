// What the daemon's engine sends for a conversation, written by hand as `cm-chat`'s
// `Conversation` numbers it (`crates/cm-chat/src/conversation/`): items added with their `seq`
// as their `order`, changed whole by id, streamed pieces appended, and the derived values only
// when they change. Scenarios say which events go out; this keeps the numbering and the items.
import type {
  ChatControls,
  ChatEndReason,
  ChatEvent,
  ChatEventBatch,
  ChatItem,
  ChatOpened,
  ChatRef,
  ChatSnapshot,
  ChatStatus,
  ItemBody,
  QueuedMessage,
} from '@/gen/proto';

export const INSTANCE = '11111111-2222-4333-8444-555555555555';
export const SESSION = '33333333-2222-4333-8444-555555555555';
export const NEXT_SESSION = '44444444-2222-4333-8444-555555555555';
export const START_MS = 1_800_000_000_000;

export const chatRef = (session = SESSION): ChatRef => ({ instance: INSTANCE, session });
export const iso = (ms: number) => new Date(ms).toISOString();

export const MODES = ['default', 'acceptEdits', 'plan', 'auto', 'bypass'] as const;
export const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];

export const IDLE: ChatStatus = { state: 'idle', isLive: true, turnTokens: 0 };

export const CONTROLS: ChatControls = {
  mode: 'default',
  modes: [...MODES],
  model: 'claude-opus-5-5',
  models: [
    { id: 'opus', label: 'Opus 5.5' },
    { id: 'sonnet', label: 'Sonnet 5.5' },
  ],
  effort: 'xhigh',
  efforts: EFFORTS,
};

export class DaemonLog {
  chat: ChatRef;
  epoch: string;
  next: number;
  now = START_MS;
  status: ChatStatus = IDLE;
  controls: ChatControls = CONTROLS;
  queue: QueuedMessage[] = [];
  title = '';
  private items: ChatItem[] = [];
  private outbox: ChatEvent[] = [];

  /** A log whose first events, before the scenario starts, the viewer's snapshot holds. */
  constructor(chat = chatRef(), epoch = 'epoch1', next = 5) {
    this.chat = chat;
    this.epoch = epoch;
    this.next = next;
  }

  at(ms: number): this {
    this.now = ms;
    return this;
  }

  private emit(body: ChatEvent['body'], at = this.now): ChatEvent {
    const event: ChatEvent = { seq: this.next, at: iso(at), body };
    this.next += 1;
    this.outbox.push(event);
    return event;
  }

  item(id: string): ChatItem {
    const found = this.items.find((item) => item.id === id);
    if (!found) throw new Error(`no item ${id}`);
    return found;
  }

  add(id: string, body: ItemBody, fallback?: string): ChatItem {
    const item: ChatItem = {
      id,
      order: this.next,
      at: iso(this.now),
      ...(fallback === undefined ? {} : { fallback }),
      body,
    };
    this.items.push(item);
    this.emit({ kind: 'itemAdded', item });
    return item;
  }

  /** The row that opens a conversation, before all else (`add_entry` with `is_first`). */
  addFirst(id: string, body: ItemBody): ChatItem {
    const item: ChatItem = { id, order: 0, at: iso(this.now), body };
    this.items.unshift(item);
    this.emit({ kind: 'itemAdded', item });
    return item;
  }

  /** The item whole, as `change_item` sends it. */
  change(id: string, change: (body: ItemBody) => ItemBody): ChatItem {
    const index = this.items.findIndex((item) => item.id === id);
    const was = this.items[index];
    if (!was) throw new Error(`no item ${id}`);
    const item = { ...was, body: change(was.body) };
    this.items[index] = item;
    this.emit({ kind: 'itemChanged', item });
    return item;
  }

  /** A run of streamed pieces, merged as the engine merges them: numbered at the first one's time. */
  append(id: string, text: string, at = this.now): void {
    const index = this.items.findIndex((item) => item.id === id);
    const was = this.items[index];
    if (!was || (was.body.kind !== 'assistant' && was.body.kind !== 'thinking')) {
      throw new Error(`no text ${id}`);
    }
    this.items[index] = { ...was, body: { ...was.body, text: was.body.text + text } };
    this.emit({ kind: 'textAppended', id, text }, at);
  }

  /**
   * Ends a streamed block with its whole text once more; thinking says when its last piece came
   * (`lastAt`, the block's own time when it had one piece).
   */
  close(id: string, lastAt?: number): ChatItem {
    return this.change(id, (body) => {
      if (body.kind === 'assistant') return { ...body, isStreaming: false };
      if (body.kind !== 'thinking') return body;
      const ended = lastAt ?? Date.parse(this.item(id).at);
      return { ...body, isStreaming: false, endedAt: iso(ended) };
    });
  }

  setStatus(patch: Partial<ChatStatus>, without: readonly (keyof ChatStatus)[] = []): void {
    const next: ChatStatus = { ...this.status, ...patch };
    for (const key of without) delete next[key];
    this.status = next;
    this.emit({ kind: 'statusChanged', status: next });
  }

  setControls(patch: Partial<ChatControls>, without: readonly (keyof ChatControls)[] = []): void {
    const next: ChatControls = { ...this.controls, ...patch };
    for (const key of without) delete next[key];
    this.controls = next;
    this.emit({ kind: 'controlsChanged', controls: next });
  }

  setQueue(queue: QueuedMessage[]): void {
    this.queue = queue;
    this.emit({ kind: 'queueChanged', queue });
  }

  cleared(next: ChatRef): void {
    this.emit({ kind: 'cleared', next });
  }

  ended(reason: ChatEndReason): void {
    this.emit({ kind: 'ended', reason });
  }

  /** Events of a kind a newer daemon has, which this viewer must step over. */
  unknown(raw: Record<string, unknown>): void {
    this.emit(raw as unknown as ChatEvent['body']);
  }

  /** What went out since the last batch, as one `chat.events`. */
  batch(): ChatEventBatch {
    const events = this.outbox;
    this.outbox = [];
    return { chat: this.chat, epoch: this.epoch, events, next: this.next };
  }

  /** Every event so far that no batch carried yet, without taking them. */
  pending(): readonly ChatEvent[] {
    return this.outbox;
  }

  snapshot(newest = 200, earlier?: string): ChatSnapshot {
    return {
      chat: this.chat,
      epoch: this.epoch,
      next: this.next,
      title: this.title,
      cwd: '/work',
      status: this.status,
      controls: this.controls,
      queue: this.queue,
      items: this.items.slice(-newest),
      ...(earlier === undefined ? {} : { earlier }),
    };
  }

  opened(newest?: number, earlier?: string): ChatOpened {
    this.outbox = [];
    return { kind: 'snapshot', ...this.snapshot(newest, earlier) };
  }

  allItems(): readonly ChatItem[] {
    return this.items;
  }
}
