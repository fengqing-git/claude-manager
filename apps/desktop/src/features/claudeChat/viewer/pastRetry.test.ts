import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ErrorCode } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, settle } from './daemonTestKit';
import { showEarlier } from './daemonWatch';
import { chatRef, DaemonLog, INSTANCE, iso, START_MS } from './fixtures/daemonLog';
import { userBody } from './fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const HOUR_MS = 3_600_000;
const PAGE = {
  items: [{ id: 'u-a', order: 9_000_000, at: iso(START_MS), body: userBody('long ago') }],
};

let tabId = '';
let fake: FakeChatClient;

const asks = () => fake.sent('chat.items').length;
const problem = () => useChatStore.getState().viewers[tabId]?.viewer.pastProblem;
const texts = () =>
  (useChatStore.getState().chats[tabId]?.items ?? []).map((item) =>
    'text' in item ? item.text : item.kind,
  );

function failWith(code: ErrorCode): void {
  fake.answer('chat.items', () => {
    throw new DaemonError({ code, message: code });
  });
}

/** The conversation is taken up: all that was said in it is in its record. */
async function takeUp(): Promise<void> {
  fake.watch.watching().push('opened', new DaemonLog().opened(200, 'hn'));
  await settle();
}

async function pass(ms: number): Promise<void> {
  vi.advanceTimersByTime(ms);
  await settle();
}

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }));
  tabId = useTerminalStore.getState().openTab(5, 'claude', '/work', { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
});

afterEach(() => {
  vi.useRealTimers();
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
});

describe('a past that did not come', () => {
  it.each<[ErrorCode, string]>([
    ['internal', 'unread'],
    ['instance_not_running', 'waiting'],
  ])('is asked for again after %s, soon at first and then once a minute', async (code, kept) => {
    failWith(code);
    await takeUp();
    expect(asks()).toBe(1);
    const waits = [1500, 3000, 6000, 12_000, 30_000, 60_000, 60_000];
    for (const [index, wait] of waits.entries()) {
      await pass(wait - 1);
      expect(asks()).toBe(index + 1);
      await pass(1);
      expect(asks()).toBe(index + 2);
      expect(problem()).toBe(kept);
    }
    fake.answer('chat.items', () => PAGE);
    await pass(60_000);
    expect(problem()).toBeNull();
    expect(texts()).toEqual(['long ago']);
    const last = asks();
    await pass(HOUR_MS);
    expect(asks()).toBe(last);
  });

  it('is asked for a few times only when there was nothing in it', async () => {
    fake.answer('chat.items', () => ({ items: [] }));
    await takeUp();
    for (const wait of [1500, 3000, 6000]) await pass(wait);
    expect(asks()).toBe(4);
    await pass(HOUR_MS);
    expect(asks()).toBe(4);
    expect(problem()).toBe('nothing');
  });

  it('is asked for as soon as the connection is back', async () => {
    failWith('disconnected');
    fake.connect('reconnecting');
    await takeUp();
    for (const wait of [1500, 3000, 6000]) await pass(wait);
    const away = asks();
    fake.answer('chat.items', () => PAGE);
    fake.connect('connected');
    await settle();
    expect(asks()).toBe(away + 1);
    expect(texts()).toEqual(['long ago']);
  });

  it('is asked for soon again once something else keeps it away, or the person asked', async () => {
    failWith('instance_not_running');
    await takeUp();
    for (const wait of [1500, 3000]) await pass(wait);
    failWith('not_found');
    await pass(6000);
    expect(asks()).toBe(4);
    await pass(1500);
    expect(asks()).toBe(5);
    await pass(3000);
    expect(asks()).toBe(6);
    showEarlier(tabId);
    await settle();
    expect(asks()).toBe(7);
    await pass(1500);
    expect(asks()).toBe(8);
  });

  it('is let go of with the tab', async () => {
    failWith('internal');
    await takeUp();
    forgetChat(tabId);
    fake.connect('connected');
    await pass(HOUR_MS);
    expect(asks()).toBe(1);
  });
});
