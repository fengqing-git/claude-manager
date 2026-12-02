// Test support for sub-sessions: chat tabs on the daemon's engine, played by hand. A stand-in for
// the daemon starts each tab's conversation, takes what the app sends as a message typed into it,
// and lets the test play Claude: asking to start, list or message sub-sessions, replying, ending
// its turn. What the app answers Claude is kept to read back. Each test file mocks the terminal
// registry, since a mock is the file's own. Only tests import this.
import { expect, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatControls, QueuedMessage } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import type { ChatDesktop, ChatRef } from '@/ipc/types';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { sendMessage } from '../composerSend';
import { type DaemonLaunch, startDaemonTab, watchDaemonHost } from '../viewer/daemonStart';
import { FakeChatClient, type FakeWatch, freshHost } from '../viewer/daemonTestKit';
import { DaemonLog, INSTANCE, iso, START_MS } from '../viewer/fixtures/daemonLog';
import { DESKTOP } from '../viewer/fixtures/desktopFrame';
import { setAccountFolders } from './accountFolders';
import { waitingFor } from './courier';
import { forgetStartsAsked } from './startLimits';
import { useSubSessionStore } from './subSessionStore';

export const SLOT = 1;
export const CWD = '/Users/me/Developer/app';
export const NOTES_ROOT = '/home/claude1/.local/share/claude-manager/session-notes';

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

/** What the app answered one of Claude's requests (`answerAppRequest`). */
export interface AppAnswer {
  request: string;
  decision: 'allow' | 'deny';
  answers: Record<string, unknown>;
  message?: string;
}

interface StartParams {
  host?: string;
  mode?: string;
  effort?: string;
  parent?: string;
  resume?: { session: string; isFork: boolean };
}

/** One conversation the stand-in runs, by its session. */
interface Played {
  chat: ChatRef;
  log: DaemonLog;
  answers: AppAnswer[];
  items: number;
}

export const terminal = () => useTerminalStore.getState();

export function chat(tabId: string) {
  const found = useChatStore.getState().chats[tabId];
  if (!found) throw new Error(`no chat for ${tabId}`);
  return found;
}

export async function pass(milliseconds: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(milliseconds);
  await vi.dynamicImportSettled();
}

export async function settle<T>(promise: Promise<T>): Promise<T> {
  let result: { value: T } | null = null;
  void promise.then((value) => {
    result = { value };
  });
  for (let waited = 0; result === null && waited < 120_000; waited += 50) await pass(50);
  if (result === null) throw new Error('never settled');
  return (result as { value: T }).value;
}

export const startCard = (tabId: string) =>
  chat(tabId).items.findLast(
    (item): item is RequestItem => item.kind === 'request' && item.request === 'session',
  );
export const childOf = (tabId: string) =>
  Object.values(terminal().tabs).find((tab) => tab.parent === tabId);
export const childrenOf = (tabId: string) =>
  Object.values(terminal().tabs).filter((tab) => tab.parent === tabId);
export const userTexts = (tabId: string) =>
  chat(tabId).items.flatMap((item) => (item.kind === 'user' ? [item.text] : []));

/** A stand-in daemon and the account's tabs on it, set up before each test and taken down after. */
export function playSubSessions() {
  let client: FakeChatClient;
  const sessions = new Map<string, Played>();
  const starts: StartParams[] = [];
  let hosts = 0;
  let requests = 0;
  /** What `chat.ask` answers a kind of question with, past the notes folder. */
  const asks = new Map<string, readonly object[]>();

  const playedOf = (session: string): Played => {
    const known = sessions.get(session);
    if (known) return known;
    const ref = { instance: INSTANCE, session };
    const played = { chat: ref, log: new DaemonLog(ref), answers: [], items: 0 };
    sessions.set(session, played);
    return played;
  };
  /** The watch each session's events go to: the one opened on it, or followed to it. */
  const followed = new Map<string, FakeWatch>();
  const watchOf = (session: string): FakeWatch | undefined => {
    const known = followed.get(session);
    if (known && !known.isClosed) return known;
    return client.watches.findLast(
      (watch) => !watch.isClosed && watch.params.chat.session === session,
    );
  };
  const onTab = (tabId: string): Played => {
    const session = useChatStore.getState().chats[tabId]?.sessionId;
    const played = session ? sessions.get(session) : undefined;
    if (!played) throw new Error(`no conversation runs in ${tabId}`);
    return played;
  };
  const push = (played: Played) => {
    const batch = played.log.batch();
    if (batch.events.length > 0) watchOf(played.chat.session)?.push('events', batch);
  };
  const isRunning = (played: Played) => played.log.status.state !== 'idle';

  /** A message reaches the CLI's box: it starts a turn. */
  function typed(played: Played, text: string): void {
    played.items += 1;
    played.log.add(`user-${played.items}`, { kind: 'user', text, images: [], fromQueue: false });
    played.log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
    push(played);
  }

  function command(params: unknown): unknown {
    const {
      chat: ref,
      key,
      action,
    } = params as {
      chat: ChatRef;
      key: string;
      action: { kind: string; [field: string]: unknown };
    };
    const played = playedOf(ref.session);
    if (action.kind === 'send') {
      const text = String(action.text);
      if (!isRunning(played)) {
        typed(played, text);
        return { outcome: 'done' };
      }
      if (played.log.queue.length >= 20) {
        throw new DaemonError({ code: 'busy', message: 'full', params: { reason: 'queueFull' } });
      }
      const entry: QueuedMessage = { id: key, key, text, images: [], isFailed: false };
      played.log.setQueue([...played.log.queue, entry]);
      push(played);
      return { outcome: 'queued', position: played.log.queue.length };
    }
    if (action.kind === 'stop' && isRunning(played)) endTurnOf(played, '', 'stopped');
    return { outcome: 'done' };
  }

  function endTurnOf(played: Played, reply: string, reason: 'done' | 'stopped' = 'done'): void {
    played.items += 1;
    if (reply !== '') {
      played.log.add(`reply-${played.items}`, {
        kind: 'assistant',
        text: reply,
        isStreaming: false,
      });
    }
    played.log.add(`turn-end-${played.items}`, { kind: 'turnEnd', reason, files: [] });
    played.log.setStatus({ state: 'idle' }, ['turnStartedAt']);
    push(played);
    // What waited goes as the next turn, in one message.
    const queued = played.log.queue;
    if (queued.length === 0) return;
    played.log.setQueue([]);
    typed(played, queued.map((entry) => entry.text).join('\n'));
  }

  function appRequest(tabId: string, kind: string, input: unknown): string {
    const played = onTab(tabId);
    requests += 1;
    const id = `r${requests}`;
    watchOf(played.chat.session)?.push('appRequest', { id, kind, input });
    return id;
  }

  function newClient(): FakeChatClient {
    return new FakeChatClient()
      .answer('chat.start', (params) => {
        const start = params as StartParams;
        starts.push(start);
        const isTakenUp = start.resume !== undefined && !start.resume.isFork;
        const session = isTakenUp ? (start.resume?.session ?? '') : crypto.randomUUID();
        const played = playedOf(session);
        if (!isTakenUp) {
          played.log.controls = {
            ...played.log.controls,
            mode: (start.mode ?? 'default') as never,
            ...(start.effort ? { effort: start.effort } : {}),
          };
        }
        return { chat: played.chat, host: start.host };
      })
      .answer('chat.command', command)
      .answer('chat.desktopCommand', (params) => {
        const { chat: ref, action } = params as {
          chat: ChatRef;
          action: { kind: string } & Partial<AppAnswer>;
        };
        if (action.kind === 'answerAppRequest') {
          const { kind: _kind, ...answer } = action;
          playedOf(ref.session).answers.push(answer as AppAnswer);
        }
        return null;
      })
      .answer('chat.ask', (params) => {
        const { question } = params as { question: { type: string; group?: string } };
        if (question.type === 'notes_folder') {
          return { replies: [{ type: 'notes_folder', path: `${NOTES_ROOT}/${question.group}` }] };
        }
        return { replies: asks.get(question.type) ?? [] };
      })
      .answer('chat.seen', () => null);
  }

  /** The tab's conversation starts on the stand-in, as its terminal pane would start it. */
  async function connect(tabId: string, launch: DaemonLaunch = {}): Promise<void> {
    const tab = terminal().tabs[tabId];
    if (!tab) throw new Error(`no tab ${tabId}`);
    hosts += 1;
    const host = freshHost(`host-${hosts}`, INSTANCE, tab.cwd);
    const started = await settle(
      startDaemonTab(tabId, client as never, host, {
        ...(tab.resume ? { resume: tab.resume } : {}),
        ...(tab.fork ? { fork: true } : {}),
        ...(tab.worktree ? { worktree: tab.worktree } : {}),
        ...launch,
      }),
    );
    expect(started).toBe(true);
    const session = useChatStore.getState().viewers[tabId]?.viewer.chat.session ?? '';
    await open(tabId, playedOf(session));
  }

  /** The tab's watch opens on the conversation, and its terminal is up. */
  async function open(tabId: string, played: Played): Promise<void> {
    terminal().updateTab(tabId, { phase: 'ready' });
    const watch = watchOf(played.chat.session);
    if (!watch) throw new Error(`no watch for ${tabId}`);
    watch.watching(`main:${tabId}`).push('opened', played.log.opened());
    watch.push('desktop', { ...DESKTOP, chat: played.chat });
    await pass(100);
  }

  /** A tab put back after the app came back watches the conversation its host still runs. */
  async function reattach(tabId: string, session: string): Promise<void> {
    const tab = terminal().tabs[tabId];
    if (!tab) throw new Error(`no tab ${tabId}`);
    hosts += 1;
    const played = playedOf(session);
    const host = freshHost(`host-${hosts}`, INSTANCE, tab.cwd);
    await settle(
      watchDaemonHost(tabId, client as never, { ...host, engine: 'daemon', chat: played.chat }),
    );
    await open(tabId, played);
  }

  return {
    connect,
    reattach,
    /** The stand-in's client, for what else the app asks of the daemon. */
    client: () => client,
    /** What each `chat.start` asked, in order. */
    starts,

    async openParent(mode?: 'default' | 'acceptEdits' | 'plan' | 'auto' | 'bypass') {
      const tabId = terminal().openTab(SLOT, 'claude', CWD, {
        chat: true,
        ...(mode ? { mode } : {}),
      });
      await connect(tabId);
      return tabId;
    },

    /** The person sends `text` from the message box. */
    async say(tabId: string, text: string): Promise<void> {
      expect(await settle(sendMessage(tabId, text, []))).toBe(true);
      await pass(100);
    },

    /** Claude replies and ends its turn. */
    async endTurn(tabId: string, reply = 'Done.'): Promise<void> {
      endTurnOf(onTab(tabId), reply);
      await pass(100);
    },

    /**
     * Lets what the app hands the conversation on others' behalf go in, Claude answering each,
     * until the conversation is idle with nothing left to hand it.
     */
    async idle(tabId: string): Promise<void> {
      for (let round = 0; round < 10; round += 1) {
        await pass(1000);
        if (!chat(tabId).isRunning && waitingFor(tabId) === 0) return;
        if (chat(tabId).isRunning) endTurnOf(onTab(tabId), 'Noted.');
      }
      throw new Error(`${tabId} never went idle`);
    },

    /** Claude asks to start a sub-session (`start_session`); the request's id. */
    async askStart(tabId: string, input: unknown): Promise<string> {
      const id = appRequest(tabId, 'startSession', input);
      await pass(100);
      return id;
    },

    /** Claude asks for its sub-sessions (`list_sessions`). */
    async askSessions(tabId: string): Promise<AppAnswer | undefined> {
      const id = appRequest(tabId, 'sessions', {});
      await pass(100);
      return onTab(tabId).answers.find((answer) => answer.request === id);
    },

    /** Claude messages one of its sub-sessions (`message_session`). */
    async askMessage(tabId: string, session: string, message: string) {
      const id = appRequest(tabId, 'sessionMessage', { session, message });
      await pass(100);
      return onTab(tabId).answers.find((answer) => answer.request === id);
    },

    /** What the bridge answers a kind of question the app asks through `chat.ask`. */
    answerAsk(type: string, replies: readonly object[]): void {
      asks.set(type, replies);
    },

    /** What the app answered Claude's requests in the tab's conversation, in order. */
    answers: (tabId: string): readonly AppAnswer[] => onTab(tabId).answers,

    /** What the session's desktop frame says, over the default one. */
    desktop(tabId: string, patch: Partial<ChatDesktop>): void {
      const played = onTab(tabId);
      watchOf(played.chat.session)?.push('desktop', { ...DESKTOP, chat: played.chat, ...patch });
    },

    /** The daemon's word on the conversation's controls changed, as `/permissions` would. */
    setControls(tabId: string, controls: Partial<ChatControls>): void {
      const played = onTab(tabId);
      played.log.setControls(controls);
      push(played);
    },

    /** `/clear`: the CLI goes on in a new session, which the tab's watch follows. */
    async clear(tabId: string): Promise<string> {
      const was = onTab(tabId);
      const watch = watchOf(was.chat.session);
      const next = playedOf(crypto.randomUUID());
      next.log.controls = was.log.controls;
      was.log.cleared(next.chat);
      push(was);
      if (watch) {
        followed.set(next.chat.session, watch);
        watch.push('followed', { previous: was.chat, chat: next.chat });
        watch.push('opened', next.log.opened());
      }
      await pass(100);
      return next.chat.session;
    },

    /** The conversation ends, as when its `claude` exited or the engine failed. */
    async end(tabId: string, reason: 'exited' | 'failed' = 'exited'): Promise<void> {
      const played = onTab(tabId);
      played.log.ended(reason);
      push(played);
      await pass(100);
    },

    setUp(): void {
      vi.useFakeTimers();
      client = newClient();
      setAccountFolders(SLOT, [CWD]);
    },

    async tearDown(): Promise<void> {
      for (const tabId of Object.keys(terminal().tabs)) {
        forgetChat(tabId);
        releaseChatHost(tabId);
      }
      terminal().closeAll();
      await pass(100);
      sessions.clear();
      followed.clear();
      asks.clear();
      starts.length = 0;
      useChatStore.setState({ chats: {}, viewers: {} });
      setAccountFolders(SLOT, null);
      forgetStartsAsked();
      useSubSessionStore.setState({ links: {}, titles: {}, records: {} });
      vi.useRealTimers();
    },
  };
}

export type SubSessionPlay = ReturnType<typeof playSubSessions>;
