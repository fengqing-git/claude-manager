import { toApiError } from '@/ipc/errors';
import type { ChatHost, ChatRecord, PluginActor } from '@/ipc/types';
import {
  chatHostOf,
  type HostClient,
  holdChatHost,
  hostClientOf,
  releaseChatHost,
} from './chatHosts';
import { readTabRecord, type TabRecord } from './tabRecord';

/**
 * What a chat tab's host keeps for the app across quits and restarts. `tab` is the tab itself,
 * written here; `chat` belongs to the chat view and is kept as it is given. `origin` says the
 * host is one the background service made for a phone, or for the plugin `plugin`, that this
 * tab took up: closing the tab gives it back rather than ending the conversation.
 */
export interface HostRecord {
  v: 1;
  tab: TabRecord;
  chat?: unknown;
  origin?: HostOrigin;
  plugin?: PluginActor;
}

/** Who a host was made for before a tab took it up. */
export type HostOrigin = 'phone' | 'plugin';

export type HostRecordPart = 'tab' | 'chat' | 'origin' | 'plugin';

const PARTS: readonly HostRecordPart[] = ['tab', 'chat', 'origin', 'plugin'];

/** Typing goes on for a moment; one write a second is plenty. */
const WRITE_DELAY_MS = 1000;
/** `MAX_CHAT_RECORD_BYTES`: the background service refuses a larger record. */
const MAX_RECORD_BYTES = 256 * 1024;
/** Other viewers writing this often in a row: the write waits for the tab's next change. */
const MAX_CONFLICTS = 3;

interface Book {
  pending: Partial<Record<HostRecordPart, unknown>>;
  /** The patch each pending part came with, counted per tab. */
  pendingAt: Partial<Record<HostRecordPart, number>>;
  seq: number;
  timer: ReturnType<typeof setTimeout> | null;
  isWriting: boolean;
  /** A patch asked to be written at once while a write was out. */
  isUrgent: boolean;
  waiters: { seq: number; resolve: (isWritten: boolean) => void }[];
}

const books = new Map<string, Book>();

function bookOf(tabId: string): Book {
  let book = books.get(tabId);
  if (!book) {
    book = {
      pending: {},
      pendingAt: {},
      seq: 0,
      timer: null,
      isWriting: false,
      isUrgent: false,
      waiters: [],
    };
    books.set(tabId, book);
  }
  return book;
}

/** A plugin as a record names it, by its store id; null for anything else. */
export function readPluginActor(value: unknown): PluginActor | null {
  if (typeof value !== 'object' || value === null) return null;
  const { id, slug, name } = value as Record<string, unknown>;
  if (typeof id !== 'string' || id === '' || typeof slug !== 'string') return null;
  return { id, slug, name: typeof name === 'string' ? name : '' };
}

/** Who the host was made for, with its plugin: a plugin's origin is nothing without one. */
function originParts(
  origin: unknown,
  plugin: PluginActor | null | undefined,
): Pick<HostRecord, 'origin' | 'plugin'> {
  if (origin === 'phone') return { origin: 'phone' };
  if (origin === 'plugin' && plugin) return { origin: 'plugin', plugin };
  return {};
}

/** A host's record as this app wrote it; null for one it cannot read. */
export function readHostRecord(record: ChatRecord): HostRecord | null {
  if (record.v !== 1) return null;
  const tab = readTabRecord(record.tab);
  if (!tab) return null;
  return {
    v: 1,
    tab,
    ...(record.chat !== undefined ? { chat: record.chat } : {}),
    ...originParts(record.origin, readPluginActor(record.plugin)),
  };
}

/** The record of the tab's host as the window has it: what was saved, and what waits to be. */
export function hostRecordOf(tabId: string): HostRecord | null {
  const host = chatHostOf(tabId);
  const saved = host ? readHostRecord(host.record) : null;
  const book = books.get(tabId);
  const tab = (book?.pending.tab as TabRecord | undefined) ?? saved?.tab;
  if (!tab) return null;
  const chat = book && 'chat' in book.pending ? book.pending.chat : saved?.chat;
  const origin = book && 'origin' in book.pending ? book.pending.origin : saved?.origin;
  const plugin =
    book && 'plugin' in book.pending ? readPluginActor(book.pending.plugin) : saved?.plugin;
  return {
    v: 1,
    tab,
    ...(chat !== undefined ? { chat } : {}),
    ...originParts(origin, plugin),
  };
}

/** The record a new host for the tab starts with: its tab, and the chat's part if it has one. */
export function recordForNewHost(tabId: string, tab: TabRecord): HostRecord {
  const book = books.get(tabId);
  const chat = book && 'chat' in book.pending ? book.pending.chat : hostRecordOf(tabId)?.chat;
  return { v: 1, tab, ...(chat !== undefined ? { chat } : {}) };
}

/**
 * Changes one part of the tab's record and saves it on its host: about a second after the last
 * change, or right away with `immediate` (and whenever the app is about to quit). Resolves to
 * whether it reached the background service; a tab without a host keeps it in memory only.
 */
export function patchHostRecord(
  tabId: string,
  part: HostRecordPart,
  value: unknown,
  options?: { immediate?: boolean },
): Promise<boolean> {
  const book = bookOf(tabId);
  book.seq += 1;
  book.pending[part] = value;
  book.pendingAt[part] = book.seq;
  const written = new Promise<boolean>((resolve) => {
    book.waiters.push({ seq: book.seq, resolve });
  });
  if (options?.immediate) {
    book.isUrgent = true;
    void writeNow(tabId);
  } else {
    if (book.timer !== null) clearTimeout(book.timer);
    book.timer = setTimeout(() => {
      book.timer = null;
      void writeNow(tabId);
    }, WRITE_DELAY_MS);
  }
  return written;
}

/** A new host took the record as it stood at `seq`: those parts are saved. */
export function noteRecordSaved(tabId: string, seq: number): void {
  const book = books.get(tabId);
  if (book) settle(book, seq, true);
}

/** Where the tab's patches have got to, for a host about to be created with them. */
export function recordSeq(tabId: string): number {
  return books.get(tabId)?.seq ?? 0;
}

function settle(book: Book, seq: number, isWritten: boolean): void {
  if (isWritten) {
    for (const part of PARTS) {
      const at = book.pendingAt[part];
      if (at !== undefined && at <= seq) {
        delete book.pending[part];
        delete book.pendingAt[part];
      }
    }
  }
  const done = book.waiters.filter((waiter) => waiter.seq <= seq);
  book.waiters = book.waiters.filter((waiter) => waiter.seq > seq);
  for (const waiter of done) waiter.resolve(isWritten);
}

function hasPending(book: Book): boolean {
  return Object.keys(book.pending).length > 0;
}

function sizeOf(record: HostRecord): number {
  return new TextEncoder().encode(JSON.stringify(record)).byteLength;
}

async function writeNow(tabId: string): Promise<void> {
  const book = books.get(tabId);
  if (!book) return;
  if (book.timer !== null) {
    clearTimeout(book.timer);
    book.timer = null;
  }
  if (book.isWriting) return;
  book.isUrgent = false;
  if (!hasPending(book)) return;
  const host = chatHostOf(tabId);
  const client = hostClientOf(tabId);
  if (!host || !client) {
    // Kept for the host the tab may still get; nobody waits on it meanwhile.
    settle(book, book.seq, false);
    return;
  }
  book.isWriting = true;
  const seq = book.seq;
  try {
    settle(book, seq, await writeRecord(tabId, host, client));
  } finally {
    book.isWriting = false;
  }
  if (books.get(tabId) !== book || !hasPending(book) || book.seq === seq) return;
  if (book.isUrgent) void writeNow(tabId);
  else if (book.timer === null) {
    book.timer = setTimeout(() => {
      book.timer = null;
      void writeNow(tabId);
    }, WRITE_DELAY_MS);
  }
}

/**
 * One write. `conflict` says another viewer wrote meanwhile: the host is read again, this tab's
 * parts go on top of what it holds now, and the write goes again, a few times at most. Any other
 * failure is tried once more the same way, in case the write went through and only its answer
 * was lost.
 */
async function writeRecord(tabId: string, host: ChatHost, client: HostClient): Promise<boolean> {
  let current = host;
  let conflicts = 0;
  let failures = 0;
  for (;;) {
    const record = hostRecordOf(tabId);
    if (!record) return false;
    if (sizeOf(record) > MAX_RECORD_BYTES) {
      console.warn('A chat tab’s record is too large to keep; it was not saved.');
      return false;
    }
    try {
      const saved = await client.call('chatHost.update', {
        host: current.id,
        record: record as unknown as ChatRecord,
        revision: current.revision,
      });
      if (chatHostOf(tabId)?.id === saved.id) holdChatHost(tabId, saved, client);
      return true;
    } catch (error) {
      const { code } = toApiError(error);
      if (code === 'not_found') {
        releaseChatHost(tabId);
        return false;
      }
      if (code === 'conflict') conflicts += 1;
      else failures += 1;
      if (conflicts > MAX_CONFLICTS || failures > 1) return false;
      const fresh = await reread(client, current);
      if (!fresh) return false;
      if (chatHostOf(tabId)?.id === fresh.id) holdChatHost(tabId, fresh, client);
      current = fresh;
    }
  }
}

async function reread(client: HostClient, host: ChatHost): Promise<ChatHost | null> {
  try {
    const hosts = await client.call('chatHost.list', { instance: host.instance });
    return hosts.find((other) => other.id === host.id) ?? null;
  } catch {
    return null;
  }
}

/** Saves whatever waits, now: the app is about to quit, or the tab to leave the window. */
export function flushHostRecords(): Promise<void> {
  const writes = [...books.keys()].map((tabId) => {
    const book = books.get(tabId);
    if (book && hasPending(book)) book.isUrgent = true;
    return writeNow(tabId);
  });
  return Promise.all(writes).then(() => {});
}

/** Forgets what the tab had waiting, as its host goes away. */
export function forgetHostRecord(tabId: string): void {
  const book = books.get(tabId);
  if (!book) return;
  if (book.timer !== null) clearTimeout(book.timer);
  books.delete(tabId);
  settle(book, Number.POSITIVE_INFINITY, false);
}

/** Forgets every record, as a relaunch of the app would. */
export function resetHostRecords(): void {
  for (const tabId of [...books.keys()]) forgetHostRecord(tabId);
}
