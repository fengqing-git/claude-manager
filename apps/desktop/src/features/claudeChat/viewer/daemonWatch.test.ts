import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatItem } from '@/gen/proto';
import { forgetChat } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { outboxOf } from '../subSession/courier';
import { linkOf } from './daemonLink';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, HELLO_ON, settle } from './daemonTestKit';
import { showEarlier } from './daemonWatch';
import { hasEngineFailed } from './engineFailure';
import { engineSwitchOf } from './engineSwitch';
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
  await startDaemonTab(
    tabId,
    fake as never,
    freshHost('h1', INSTANCE),
    {},
    engineSwitchOf(HELLO_ON as never),
  );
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

  it('leaves the past to the person once the snapshot holds what they said', () => {
    fake.watch.push('opened', log.opened(200, 'hb.u-a'));
    expect(fake.sent('chat.items')).toEqual([]);
    expect(texts()).toBe('first');
  });

  it('leaves the tab to its terminal when the engine fails, and offers the old way back', () => {
    log.ended('failed');
    fake.watch.push('events', log.batch());
    expect(chat()).toMatchObject({
      phase: 'unavailable',
      reason: 'bridge_failed',
      pane: 'terminal',
    });
    expect(hasEngineFailed(tabId)).toBe(true);
    expect(linkOf(tabId)).toBeNull();
  });

  it('tells the conversation it was started from when a turn ends, once', () => {
    const parent = useTerminalStore.getState().openTab(5, 'claude', '/work', { chat: true });
    useTerminalStore.getState().setParent(tabId, parent);
    log.add('assistant-2', assistantBody('all done'));
    log.add('summary-3', { kind: 'turnEnd', reason: 'done', files: [] });
    const batch = log.batch();
    fake.watch.push('events', batch);
    // The same events again, as after a reconnect, report nothing more.
    fake.watch.push('events', batch);
    expect(outboxOf(parent)).toEqual([
      expect.objectContaining({
        kind: 'report',
        report: expect.objectContaining({ outcome: 'answer', reply: 'all done' }),
      }),
    ]);
    useTerminalStore.getState().closeTab(parent);
  });

  it('draws the start card Claude asks the app for, and drops it when the CLI takes it back', () => {
    fake.watch.push('appRequest', {
      id: 'r1',
      kind: 'startSession',
      input: { title: 'Tests', prompt: 'Run the tests' },
      isWithdrawn: false,
    });
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'request',
      id: 'request-r1',
      request: 'session',
      state: 'pending',
    });
    fake.watch.push('appRequest', { id: 'r1', kind: 'startSession', isWithdrawn: true });
    expect(chat()?.items.at(-1)).toMatchObject({ id: 'request-r1', state: 'cancelled' });
  });
});
