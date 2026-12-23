import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatControls, ChatItem } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { LIVES_ON_MS } from '../stopped/endConversation';
import { linkOf } from './daemonLink';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, settle } from './daemonTestKit';
import { showEarlier } from './daemonWatch';
import { hasEngineFailed } from './engineFailure';
import { chatRef, DaemonLog, INSTANCE, NEXT_SESSION } from './fixtures/daemonLog';
import { assistantBody, userBody } from './fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;

const chat = () => useChatStore.getState().chats[tabId];
const texts = () =>
  (chat()?.items ?? []).map((item) => ('text' in item ? item.text : item.kind)).join(' | ');

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => ({ outcome: 'done' }));
  tabId = useTerminalStore.getState().openTab(5, 'claude', '/work', { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
  useTerminalStore.getState().updateTab(tabId, { phase: 'ready' });
  log = new DaemonLog();
  log.add('user-1', userBody('first'));
  fake.watch.watching().push('opened', log.opened());
});

afterEach(() => {
  vi.useRealTimers();
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
});

describe('the watch', () => {
  it('applies each batch in order, and opens again after the last event held at a gap', () => {
    log.add('assistant-2', assistantBody('one'));
    fake.watch.push('events', log.batch());
    log.add('assistant-3', assistantBody('lost'));
    log.batch();
    log.add('assistant-4', assistantBody('after the gap'));
    fake.watch.push('events', log.batch());
    expect(texts()).toBe('first | one');
    // The gap is filled from the event after the last one held, on a new watch.
    expect(fake.watches).toHaveLength(2);
    expect(fake.watches[0]?.isClosed).toBe(true);
    const after = (fake.watch.params as { after: number }).after;
    expect(fake.watch.params).toMatchObject({ epoch: 'epoch1', place: 'tab' });
    const missed = log.allItems().filter((item) => item.order > after);
    fake.watch.push('opened', {
      kind: 'events',
      events: missed.map((item: ChatItem) => ({
        seq: item.order,
        at: item.at,
        body: { kind: 'itemAdded', item },
      })),
      next: log.next,
      hasLater: false,
    });
    expect(texts()).toBe('first | one | lost | after the gap');
    // The same events again change nothing.
    fake.watch.push('events', { chat: chatRef(), epoch: 'epoch1', events: [], next: log.next });
    expect(texts()).toBe('first | one | lost | after the gap');
  });

  it('opens again after a stream that fell behind, from where it was', () => {
    fake.connect('reconnecting');
    fake.watch.end({ code: 'disconnected', message: 'gone' });
    log.add('assistant-2', assistantBody('while away'));
    fake.connect('connected');
    // The snapshot held every event up to 5.
    expect(fake.watch.params).toMatchObject({ epoch: 'epoch1', after: 5 });
    fake.watch.push('events', log.batch());
    expect(texts()).toBe('first | while away');
    // A daemon that keeps cutting it short is let be after a few tries.
    for (let tries = 0; tries < 6; tries += 1) {
      fake.watch.end({ code: 'busy', message: 'behind' });
      vi.advanceTimersByTime(2000);
    }
    expect(hasEngineFailed(tabId)).toBe(true);
    expect(chat()).toMatchObject({ phase: 'unavailable', pane: 'terminal' });
  });

  it('follows the conversation after `/clear` on the same stream', () => {
    const next = chatRef(NEXT_SESSION);
    log.cleared(next);
    fake.watch.push('events', log.batch());
    fake.watch.push('followed', { previous: chatRef(), chat: next });
    expect(linkOf(tabId)?.chat).toEqual(next);
    const after = new DaemonLog(next, 'epoch2', 3);
    after.add('user-1', userBody('a fresh start'));
    fake.watch.push('opened', after.opened());
    expect(chat()?.sessionId).toBe(NEXT_SESSION);
    expect(texts()).toBe('a fresh start');
  });

  it('loads older items a page at a time when the person scrolls up to them', async () => {
    const older = new DaemonLog(chatRef(), 'epoch1', 1);
    const early = older.add('user-0', userBody('long ago'));
    fake.watch.push('opened', log.opened(200, 'o1'));
    expect(useChatStore.getState().viewers[tabId]?.viewer.earlier).toBe('o1');
    fake.answer('chat.items', () => ({ items: [{ ...early, order: 0 }] }));
    showEarlier(tabId);
    await settle();
    expect(fake.sent('chat.items')).toEqual([{ chat: chatRef(), cursor: 'o1' }]);
    expect(texts()).toBe('long ago | first');
    expect(useChatStore.getState().viewers[tabId]?.viewer.earlier).toBeNull();
  });

  it('shows the past of a conversation taken up again at once, and what comes next after it', async () => {
    // The record's items come with orders of their own, far past memory's.
    const record = (id: string, order: number, body: ChatItem['body']): ChatItem => ({
      id,
      order,
      at: '2026-11-21T08:00:00.000Z',
      body,
    });
    fake.answer('chat.items', () => ({
      items: [
        record('u-a', 487_000_000, userBody('fix the login page')),
        record('a-b-0', 487_001_024, assistantBody('Done.')),
      ],
      earlier: 'hb.u-a',
    }));
    const resumed = new DaemonLog(chatRef(), 'epoch2', 1);
    fake.watch.push('opened', resumed.opened(200, 'hn'));
    expect(fake.sent('chat.items')).toEqual([{ chat: chatRef(), cursor: 'hn' }]);
    expect(chat()?.isLoadingHistory).toBe(true);
    await settle();
    expect(chat()?.isLoadingHistory).toBe(false);
    expect(texts()).toBe('fix the login page | Done.');
    expect(useChatStore.getState().viewers[tabId]?.viewer.earlier).toBe('hb.u-a');

    resumed.add('user-1', userBody('carry on'));
    resumed.add('assistant-2', assistantBody('Carried on.'));
    fake.watch.push('events', resumed.batch());
    expect(texts()).toBe('fix the login page | Done. | carry on | Carried on.');
  });

  describe('when the daemon started the conversation again', () => {
    const notices = () => (chat()?.items ?? []).filter((item) => item.kind === 'notice');
    /** The conversation goes on as the daemon has it now: in an epoch of its own. */
    const goOn = (epoch: string, controls: Partial<ChatControls>, said: string[] = []) => {
      const relaunched = new DaemonLog(chatRef(), epoch, 1);
      relaunched.controls = { ...relaunched.controls, ...controls };
      for (const [at, text] of said.entries()) relaunched.add(`user-${at}`, userBody(text));
      fake.watch.push('opened', relaunched.opened());
      return relaunched;
    };

    it('says that full access is off, where it happened', () => {
      goOn('epoch2', { mode: 'bypass' });
      expect(notices()).toEqual([]);
      const relaunched = goOn('epoch3', { mode: 'default' });
      expect(notices()).toMatchObject([{ code: 'full_access_ended', detail: 'default' }]);
      relaunched.add('user-9', userBody('carry on'));
      fake.watch.push('events', relaunched.batch());
      expect(texts()).toMatch(/notice \| carry on$/);
    });

    it('says so once, at the newest start, however often that happens', () => {
      goOn('epoch2', { mode: 'bypass' });
      const relaunched = goOn('epoch3', { mode: 'default' });
      relaunched.add('user-9', userBody('carry on'));
      fake.watch.push('events', relaunched.batch());
      const again = goOn('epoch4', { mode: 'default' }, ['carry on']);
      expect(texts()).toBe('carry on | notice');
      again.add('user-10', userBody('and on'));
      fake.watch.push('events', again.batch());
      expect(texts()).toBe('carry on | notice | and on');

      goOn('epoch5', { mode: 'bypass' });
      expect(notices()).toEqual([]);
      goOn('epoch6', { mode: 'acceptEdits' });
      expect(notices()).toMatchObject([{ detail: 'acceptEdits' }]);
      // The person chose another mode since: this start changed nothing.
      goOn('epoch7', { mode: 'plan' });
      expect(notices()).toEqual([]);
    });

    it('says nothing where it stayed on, or the person was leaving it', () => {
      goOn('epoch2', { mode: 'bypass' });
      goOn('epoch3', { mode: 'bypass', switching: { mode: 'default' } });
      goOn('epoch4', { mode: 'default' });
      expect(notices()).toEqual([]);
    });
  });

  it('leaves the past to the person once the snapshot holds what they said', () => {
    fake.watch.push('opened', log.opened(200, 'hb.u-a'));
    expect(fake.sent('chat.items')).toEqual([]);
    expect(texts()).toBe('first');
  });

  it('opens afresh, once, when the daemon no longer knows where the older items begin', async () => {
    fake.answer('chat.items', () => {
      throw new DaemonError({ code: 'invalid_request', message: 'stale' });
    });
    fake.watch.push('opened', log.opened(200, 'hb.old'));
    showEarlier(tabId);
    await settle();
    expect(fake.watches).toHaveLength(2);
    expect(fake.watch.params).not.toHaveProperty('epoch');
    fake.watch.push('opened', log.opened(200, 'hb.new'));
    await settle();
    expect(fake.sent('chat.items')).toEqual([
      { chat: chatRef(), cursor: 'hb.old' },
      { chat: chatRef(), cursor: 'hb.new' },
    ]);
    // Refused again, that is no matter of the cursor: the tab stays as it is.
    expect(fake.watches).toHaveLength(2);
    expect(texts()).toBe('first');
  });

  it('follows a snapshot that names the conversation it went on as', () => {
    const next = chatRef(NEXT_SESSION);
    const after = new DaemonLog(next, 'epoch2', 3);
    after.add('user-1', userBody('went on'));
    fake.watch.push('opened', after.opened());
    expect(linkOf(tabId)?.chat).toEqual(next);
    expect(chat()?.sessionId).toBe(NEXT_SESSION);
    expect(texts()).toBe('went on');
  });

  it('leaves the tab to its terminal when the engine fails, and offers the old way back', () => {
    log.ended('failed');
    fake.watch.push('events', log.batch());
    vi.advanceTimersByTime(LIVES_ON_MS);
    expect(chat()).toMatchObject({
      phase: 'unavailable',
      reason: 'bridge_failed',
      pane: 'terminal',
    });
    expect(hasEngineFailed(tabId)).toBe(true);
    expect(linkOf(tabId)).toBeNull();
  });

  it('leaves what Claude asks the app itself to the daemon, and draws its start card', () => {
    // One that still comes goes unheard: the daemon's own rules answer it now.
    fake.watch.push('appRequest', {
      id: 'r1',
      kind: 'startSession',
      input: { title: 'Tests', prompt: 'Run the tests' },
      isWithdrawn: false,
    });
    expect(chat()?.items.some((item) => item.kind === 'request')).toBe(false);
    log.add('request-r1', {
      kind: 'card',
      ask: { kind: 'subSession', title: 'Tests', prompt: 'Run the tests' },
      state: { state: 'pending' },
    });
    fake.watch.push('events', log.batch());
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'request',
      id: 'request-r1',
      request: 'session',
      state: 'pending',
    });
    log.change('request-r1', (body) => ({ ...body, state: { state: 'cancelled' } }) as never);
    fake.watch.push('events', log.batch());
    expect(chat()?.items.at(-1)).toMatchObject({ id: 'request-r1', state: 'cancelled' });
  });
});

describe('a snapshot the tab cannot read', () => {
  const unreadable = () => {
    const { status: _, ...rest } = new DaemonLog(chatRef(), 'epoch2').snapshot();
    return { kind: 'snapshot', ...rest };
  };

  it('is asked for again, and never shown as an empty conversation', async () => {
    fake.answer('chat.start', () => ({ chat: chatRef(NEXT_SESSION), host: 'h2' }));
    const other = useTerminalStore.getState().openTab(5, 'claude', '/work', { chat: true });
    await startDaemonTab(other, fake as never, freshHost('h2', INSTANCE), {});
    const shown = () => useChatStore.getState().chats[other];
    const first = fake.watch.push('opened', { ...unreadable(), chat: chatRef(NEXT_SESSION) });
    expect(first.isClosed).toBe(true);
    expect(shown()).toMatchObject({ pane: 'terminal' });
    expect(shown()?.phase).not.toBe('active');
    vi.advanceTimersByTime(2000);
    expect(fake.watch).not.toBe(first);
    fake.watch.push('opened', new DaemonLog(chatRef(NEXT_SESSION)).opened());
    expect(shown()).toMatchObject({ phase: 'active', pane: 'chat' });
    forgetChat(other);
    releaseChatHost(other);
    useTerminalStore.getState().closeTab(other);
  });

  it('leaves the tab to its terminal after a few', () => {
    for (let tries = 0; tries < 6; tries += 1) {
      expect(hasEngineFailed(tabId)).toBe(false);
      fake.watch.push('opened', unreadable());
      vi.advanceTimersByTime(2000);
    }
    expect(hasEngineFailed(tabId)).toBe(true);
    expect(chat()).toMatchObject({ phase: 'unavailable', pane: 'terminal' });
  });
});
