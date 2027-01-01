// The daemon's side of `chat.watch` for tests of random orders (`feed.rs`, `opening.rs` and
// `log.rs` of cm-daemon and cm-chat): pages, a log that keeps its newest events alone, batches too
// large to send, a name given in place, `/clear`, a program started anew, a window that falls
// behind. A test that imports this mocks `@/features/terminal/terminalRegistry`.
import { act } from '@testing-library/react';
import { vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatEvent, ChatOpened, ChatRef, Provider } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import type { ChatHost } from '@/ipc/types';
import { useChatStore } from '../../chatStore';
import { forgetChat } from '../../chatTabs';
import { saidProvider } from '../../provider';
import { startDaemonTab } from '../daemonStart';
import { FakeChatClient, type FakeWatch, freshHost, settle } from '../daemonTestKit';
import { showEarlier } from '../daemonWatch';
import { CONTROLS, chatRef, DaemonLog, INSTANCE } from './daemonLog';
import type { Random } from './fuzzItems';
import { userBody } from './messages';

const KEPT_EVENTS = 14;
const PAGE_EVENTS = 4;
const PAGE_ITEMS = 8;
const TURNS = 12;
export const REOPEN_MS = 2000;

const gone = () => new DaemonError({ code: 'disconnected', message: 'gone' });

/** The newest of `items`, with the cursor to those before them. */
function pageOf<T extends { order: number }>(items: readonly T[]) {
  const page = items.slice(-PAGE_ITEMS);
  return { items: page, ...(items.length > page.length ? { earlier: `o${page[0]?.order}` } : {}) };
}

/** One log, with the events it still has. */
class Log {
  readonly made: DaemonLog;
  readonly events: ChatEvent[] = [];
  readonly said: string[] = [];

  constructor(chat: ChatRef, epoch: string, said: readonly string[] = []) {
    this.made = new DaemonLog(chat, epoch, 1);
    this.made.controls = CONTROLS;
    for (const words of said) this.say(words);
  }

  /** What was told since the last time. */
  take(): ChatEvent[] {
    const { events } = this.made.batch();
    this.events.push(...events);
    this.events.splice(0, Math.max(0, this.events.length - KEPT_EVENTS));
    return events;
  }

  say(words: string): ChatEvent[] {
    this.made.add(`user-${this.said.length}`, userBody(words));
    this.said.push(words);
    return this.take();
  }

  /** `chat.open`: the events after `after` while they are there, else a snapshot. */
  open(epoch: string | undefined, after: number | undefined): ChatOpened {
    const { made } = this;
    const first = this.events[0]?.seq ?? made.next;
    const isThere = after !== undefined && after < made.next && after + 1 >= first;
    if (epoch !== made.epoch || !isThere) return this.snapshot();
    const events = this.events.filter(({ seq }) => seq > after).slice(0, PAGE_EVENTS);
    const next = (events.at(-1)?.seq ?? made.next - 1) + 1;
    return { kind: 'events', events, next, hasLater: next < made.next };
  }

  snapshot(): ChatOpened {
    return { ...this.made.opened(PAGE_ITEMS), ...pageOf(this.made.allItems()) } as ChatOpened;
  }
}

/** One watch's feed: where it stands in which log, and what it has yet to give. */
interface Feed {
  watch: FakeWatch;
  log: Log;
  /** What it calls the conversation. */
  chat: ChatRef;
  next: number;
  pending: ChatEvent[];
  frames: (() => void)[];
}

export type Begun = 'new' | 'resumed' | 'fork';

/** Which way things go for a message; without it each gets there at once. */
export type Luck = Random | null;

/** A tab with `provider`'s conversation, and the daemon that runs it; `seed` makes its names. */
export async function playDaemon(
  provider: Provider,
  begun: Begun,
  seed: number,
  luck: Luck = null,
) {
  let made = 0;
  const nameNext = () => {
    made += 1;
    const [head, tail] = [String(made).padStart(8, '0'), String(seed).padStart(12, '0')];
    return chatRef(`${head}-2222-4333-8444-${tail}`);
  };
  const epochNext = () => {
    made += 1;
    return `epoch-${seed}-${made}`;
  };
  const fake = new FakeChatClient();
  let live = new Log(nameNext(), epochNext(), begun === 'new' ? [] : ['before 1', 'before 2']);
  /** Every name of the one that runs, by session. */
  const names = new Set([live.made.chat.session]);
  /** Those `/clear` ended, by every name they had. */
  const ended = new Map<string, Log>();
  const logs = new Set([live]);
  let feed: Feed | null = null;
  /** What each watch asked for. */
  const asked: string[] = [];
  const keys = new Set<string>();
  let words = 0;

  const isOn = (one: Feed | null): one is Feed => one !== null && !one.watch.isClosed;
  /** The feed of the one that runs, while the tab watches it. */
  const own = () => (isOn(feed) && feed.log === live ? feed : null);
  const hear = (events: readonly ChatEvent[]) => {
    const to = own();
    if (!to) return;
    to.pending.push(...events);
    to.next = live.made.next;
  };
  const give = (to: Feed, frame: 'opened' | 'events' | 'followed', value: object) => {
    const copy = structuredClone(value);
    const whole = frame === 'opened' ? { ...copy, ...saidProvider(provider) } : copy;
    to.frames.push(() => void to.watch.push(frame, whole));
  };
  const flush = (to: Feed) => {
    const { epoch } = to.log.made;
    while (to.pending.length > 0) {
      const events = to.pending.splice(0, PAGE_EVENTS);
      give(to, 'events', { chat: to.chat, epoch, events, next: (events.at(-1)?.seq ?? 0) + 1 });
    }
  };
  const follow = (to: Feed) => {
    flush(to);
    Object.assign(to, { log: live, chat: live.made.chat, next: live.made.next, pending: [] });
    give(to, 'followed', { chat: live.made.chat });
    give(to, 'opened', live.snapshot());
  };
  const end = (code: 'disconnected' | 'busy') => {
    if (!isOn(feed)) return;
    const { watch } = feed;
    feed = null;
    if (code === 'disconnected') fake.connect('reconnecting');
    watch.end({ code, message: 'gone' });
  };

  /** Gives the tab's newest watch what it asked for. */
  const serve = () => {
    const { watch } = fake;
    if (watch.isClosed || feed?.watch === watch) return;
    const { chat, epoch, after } = watch.params;
    asked.push(`${chat.session.slice(0, 8)} ${epoch ?? '-'} ${after ?? '-'}`);
    const log = names.has(chat.session) ? live : ended.get(chat.session);
    if (!log) {
      watch.end({ code: 'not_found', message: 'unknown' });
      return;
    }
    const opened = log.open(epoch ?? undefined, after ?? undefined);
    const next = 'next' in opened ? opened.next : log.made.next;
    feed = { watch, log, chat: log.made.chat, next, pending: [], frames: [] };
    give(feed, 'opened', opened);
    if (opened.kind === 'events' && opened.hasLater) {
      feed.pending.push(...log.events.filter(({ seq }) => seq >= next));
      feed.next = log.made.next;
      flush(feed);
    }
    if (log !== live) follow(feed);
  };

  const steps = {
    say() {
      words += 1;
      hear(live.say(`words ${words}`));
    },
    flush: () => void (isOn(feed) && flush(feed)),
    /** What waits goes as an empty batch with a later `next`. */
    tooLarge() {
      if (!isOn(feed) || feed.pending.length === 0) return;
      feed.pending = [];
      give(feed, 'events', {
        chat: feed.chat,
        epoch: feed.log.made.epoch,
        events: [],
        next: feed.next,
      });
    },
    deliver: () => void feed?.frames.shift()?.(),
    name() {
      // Claude names a fork once; the others may name one again.
      if (provider === 'claude' && names.size > 1) return;
      const to = own();
      if (to) flush(to);
      live.made.chat = nameNext();
      names.add(live.made.chat.session);
      if (to) follow(to);
    },
    clear() {
      const [was, to] = [live, own()];
      live = new Log(nameNext(), `${was.made.epoch}-1`);
      logs.add(live);
      was.made.cleared(live.made.chat);
      const last = was.take();
      to?.pending.push(...last);
      for (const session of names) ended.set(session, was);
      names.clear();
      names.add(live.made.chat.session);
      if (to) follow(to);
    },
    /** Another program goes on with it: a new log, with what was said still in it. */
    rebuild() {
      const [was, to] = [live, own()];
      live = new Log(was.made.chat, epochNext(), was.said);
      logs.delete(was);
      logs.add(live);
      if (!to) return;
      flush(to);
      Object.assign(to, { log: live, next: live.made.next });
      give(to, 'opened', live.snapshot());
    },
    drop: () => end('disconnected'),
    fallBehind: () => end('busy'),
    connect: () => fake.connect('connected'),
    wait: () => void vi.advanceTimersByTime(REOPEN_MS),
    scrollUp: () => showEarlier(id),
  };

  const isAway = () => fake.connectionState() !== 'connected';
  /** The connection drops under a call. */
  const lost = () => {
    steps.drop();
    return gone();
  };
  fake
    .answer('chat.start', () => ({ chat: live.made.chat, host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', async (params) => {
      const { chat, key, action } = params as {
        chat: ChatRef;
        key: string;
        action: { kind: string; text: string };
      };
      if (action.kind !== 'send') return { outcome: 'done' };
      const fate = luck?.below(8);
      await settle(luck?.below(6) ?? 0);
      if (fate === 0 || isAway()) throw lost();
      // Only Claude's own refuses the name a fork went by before.
      if (provider === 'claude' && chat.session !== live.made.chat.session) {
        const params = { reason: 'otherChat' };
        throw new DaemonError({ code: 'invalid_request', message: 'other', params });
      }
      if (!keys.has(key)) {
        keys.add(key);
        hear(live.say(action.text));
      }
      if (fate === 1) throw lost();
      await settle(luck?.below(6) ?? 0);
      if (isAway()) throw lost();
      return { outcome: 'done' };
    })
    .answer('chat.sendState', (params) => {
      if (isAway()) throw gone();
      const { key } = params as { key: string };
      return { state: keys.has(key) ? 'taken' : 'unknown', epoch: live.made.epoch };
    })
    .answer('chat.items', (params) => {
      const { chat, cursor } = params as { chat: ChatRef; cursor: string };
      const log = names.has(chat.session) ? live : ended.get(chat.session);
      const before = Number(cursor.slice(1));
      return pageOf(log?.made.allItems().filter(({ order }) => order < before) ?? []);
    });

  const { openTab, updateTab } = useTerminalStore.getState();
  const resume = '99999999-2222-4333-8444-555555555555';
  const launch = {
    ...(begun === 'new' ? {} : { resume }),
    ...(begun === 'fork' ? { fork: true } : {}),
  };
  const id = openTab(4, 'claude', '/work', { chat: true, ...saidProvider(provider), ...launch });
  const host: ChatHost = { ...freshHost('h1', INSTANCE), ...saidProvider(provider) };
  await act(async () => {
    await startDaemonTab(id, fake as never, host, launch);
    updateTab(id, { phase: 'ready' });
  });
  serve();

  return {
    id,
    fake,
    steps,
    asked,
    /** The conversation that runs: its name, and all that was said in it. */
    live: () => ({ chat: live.made.chat, said: live.said }),
    /** One step, and what the tab and the daemon make of it. */
    async take(step: () => void) {
      step();
      serve();
      await settle(TURNS);
      serve();
    },
    /** Everything gets there, however often the tab asks again. */
    async quiet() {
      for (let round = 0; round < 8; round += 1) {
        steps.connect();
        steps.wait();
        serve();
        steps.flush();
        while (feed && feed.frames.length > 0) {
          steps.deliver();
          serve();
          await settle(TURNS);
          serve();
        }
        await settle(TURNS);
      }
    },
    /** What the person sees that was said. */
    shown: () =>
      (useChatStore.getState().chats[id]?.items ?? []).flatMap((item) =>
        item.kind === 'user' ? item.text : [],
      ),
    /** Whether `texts` were said one after another in one conversation, with none left out. */
    isRun: (texts: readonly string[], inLive = false) =>
      [...logs].some((log) => {
        if (inLive && log !== live) return false;
        const from = log.said.indexOf(texts[0] ?? '');
        return (
          texts.length === 0 || (from >= 0 && texts.every((t, at) => log.said[from + at] === t))
        );
      }),
    close() {
      forgetChat(id);
      releaseChatHost(id);
      useTerminalStore.getState().closeTab(id);
      useChatStore.setState({ chats: {}, viewers: {} });
    },
  };
}

export type PlayedDaemon = Awaited<ReturnType<typeof playDaemon>>;
export type Step = keyof PlayedDaemon['steps'];
