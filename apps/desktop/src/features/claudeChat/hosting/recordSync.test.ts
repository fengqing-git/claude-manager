import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { answerRequest, forgetChat, startChatBridge } from '../bridgeSession';
import { selectWaitingMessageCount, useChatStore } from '../chatStore';
import { CHAT_PROTOCOL } from '../cliSupport';
import { MAX_PROMPT_CHARS, type PendingImage } from '../composerFiles';
import { setDraftText } from '../draft/draftStore';
import { installHostSeam } from '../hostSeam';
import { enqueue } from '../queue/waitingQueue';
import { post } from '../subSession/courier';
import { type ChatRecord, MAX_CHAT_RECORD_BYTES, recordBytes } from './chatRecord';
import { hostEndedKey } from './hostEnded';
import { chatHostOf, fakeSeam, type HeldDaemon, heldDaemon } from './hostTestKit';
import { flushChatRecords } from './recordSync';

vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  readTerminalTail: () => '',
  inputTerminal: () => {},
}));

const HOST = 'host-1';
const SESSION = '0192e4c1-8f00-7000-8000-000000000001';
const READY = { type: 'ready', pluginDir: '/p', rendezvous: '/r.json', cli: '2.1.325' };
const HELLO = { type: 'hello', protocol: CHAT_PROTOCOL, cli: '2.1.325', session: SESSION };

let daemon: HeldDaemon;
let side: ReturnType<typeof fakeSeam>;
let uninstall: () => void;
let tabId: string;

const latest = () => side.records.get(tabId) as ChatRecord;
const image = (id: string): PendingImage => ({
  id,
  ext: 'png',
  preview: `blob:${id}`,
  file: new Blob([new Uint8Array([137, 80, 78, 71])], { type: 'image/png' }),
});

beforeEach(() => {
  vi.useFakeTimers();
  let nextUrl = 1;
  URL.createObjectURL = vi.fn(() => `blob:kept-${nextUrl++}`);
  URL.revokeObjectURL = vi.fn();
  daemon = heldDaemon();
  side = fakeSeam(daemon.client);
  uninstall = installHostSeam(side.seam);
  tabId = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
  side.hosts.set(tabId, HOST);
  void startChatBridge(tabId, { client: daemon.client, instance: 'account' }, '/work');
  daemon.open(HOST);
  daemon.say(HOST, READY);
  daemon.say(HOST, HELLO);
});

afterEach(() => {
  uninstall();
  for (const open of Object.keys(useChatStore.getState().chats)) forgetChat(open);
  useTerminalStore.getState().closeAll();
  vi.useRealTimers();
});

describe('writing the chat part of the record', () => {
  it('writes what is typed once typing stops, and leaves the waiting to the tab side', async () => {
    await vi.advanceTimersByTimeAsync(1000);
    const before = side.patches.length;
    setDraftText(tabId, 'h');
    setDraftText(tabId, 'he');
    setDraftText(tabId, 'hello');
    expect(side.patches).toHaveLength(before);
    await vi.advanceTimersByTimeAsync(300);
    expect(side.patches.slice(before)).toEqual([
      { tabId, value: expect.objectContaining({ draft: 'hello' }), isImmediate: false },
    ]);
  });

  it('keeps how far into the bridge’s log the app has read, and what the tab was started with', async () => {
    await vi.advanceTimersByTimeAsync(300);
    expect(latest()).toMatchObject({
      v: 1,
      seenSeq: 2,
      launch: { resume: null, fork: false, effort: 'xhigh', model: null },
      cli: '2.1.325',
      session: SESSION,
      pane: 'chat',
    });
  });

  it('writes at once a message queued, and a card answered', async () => {
    daemon.say(HOST, { type: 'event', event: { kind: 'turn_start', turn: 't', session: SESSION } });
    expect(enqueue(tabId, 'later', [])).toBe(true);
    expect(side.patches.at(-1)).toMatchObject({
      isImmediate: true,
      value: { waiting: [{ text: 'later', state: 'waiting' }] },
    });
    daemon.say(HOST, { type: 'permission', id: '5', kind: 'permission', tool: 'Bash', input: {} });
    answerRequest(tabId, 'request-5', 'allow');
    expect(side.patches.at(-1)?.isImmediate).toBe(true);
  });

  it('queues a message too large to keep all the same, and keeps the record within bounds', () => {
    daemon.say(HOST, { type: 'event', event: { kind: 'turn_start', turn: 't', session: SESSION } });
    expect(enqueue(tabId, 'short', [])).toBe(true);
    expect(enqueue(tabId, '字'.repeat(MAX_PROMPT_CHARS), [])).toBe(true);
    expect(useChatStore.getState().chats[tabId]?.waiting).toHaveLength(2);
    expect(latest().waiting).toMatchObject([{ text: 'short' }]);
    expect(recordBytes(latest())).toBeLessThanOrEqual(MAX_CHAT_RECORD_BYTES);
  });

  it('keeps a report still to go in, at once', () => {
    const report = { id: 's-1', title: 'Docs', outcome: 'answer' as const, reply: 'Done.' };
    post(tabId, { kind: 'report', report });
    expect(side.patches.at(-1)).toMatchObject({
      isImmediate: true,
      value: { outbox: [{ kind: 'report', report }] },
    });
  });

  it('writes every tab at once before quitting', () => {
    const before = side.patches.length;
    flushChatRecords();
    expect(side.patches.slice(before)).toEqual([
      { tabId, value: expect.objectContaining({ v: 1 }), isImmediate: true },
    ]);
  });

  it('keeps a waiting message’s pictures on the host, and lets them go once it went', async () => {
    daemon.say(HOST, { type: 'event', event: { kind: 'turn_start', turn: 't', session: SESSION } });
    enqueue(tabId, 'look', [image('a'), image('b')]);
    expect(latest().waiting).toEqual([
      { id: expect.any(String), text: 'look', images: [], state: 'waiting', isMissingImages: true },
    ]);
    await vi.waitFor(() =>
      expect(latest().waiting).toEqual([
        { id: expect.any(String), text: 'look', images: ['img1', 'img2'], state: 'waiting' },
      ]),
    );
    expect([...daemon.images.keys()]).toEqual(['img1', 'img2']);
    useChatStore.getState().updateWaiting(tabId, () => []);
    expect(latest().waiting).toEqual([]);
    expect(daemon.images.size).toBe(0);
  });

  it('writes nothing for a tab being put back until all it held is back', async () => {
    const other = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
    side.hosts.set(other, 'host-2');
    side.records.set(other, {
      v: 1,
      seenSeq: 0,
      launch: { resume: null, fork: false, claim: null, mode: null, worktree: null },
      waiting: [{ id: 'w1', text: 'kept', images: [] }],
    });
    side.restore(other, chatHostOf('host-2'));
    expect(side.patches.filter((patch) => patch.tabId === other)).toEqual([]);
    await vi.advanceTimersByTimeAsync(0);
    expect(side.records.get(other)).toMatchObject({
      waiting: [{ id: 'w1', text: 'kept', state: 'waiting' }],
    });
    forgetChat(other);
  });
});

describe('reading the chat part back', () => {
  it('puts waiting messages back with their pictures; one missing a picture comes back stopped', async () => {
    daemon.say(HOST, { type: 'event', event: { kind: 'turn_start', turn: 't', session: SESSION } });
    enqueue(tabId, 'look', [image('a')]);
    await vi.waitFor(() => expect(latest().waiting[0]?.images).toEqual(['img1']));
    const record = latest();
    const other = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
    side.hosts.set(other, HOST);
    side.records.set(other, {
      ...record,
      waiting: [...record.waiting, { id: 'w2', text: 'gone', images: ['img9'], state: 'waiting' }],
    });
    uninstall();
    forgetChat(tabId);
    uninstall = installHostSeam(side.seam);
    side.restore(other, chatHostOf(HOST));
    await vi.waitFor(() => expect(useChatStore.getState().chats[other]?.waiting).toHaveLength(2));
    const [kept, lost] = useChatStore.getState().chats[other]?.waiting ?? [];
    expect(kept).toMatchObject({ text: 'look', state: 'waiting', images: [{ ext: 'png' }] });
    expect(await kept?.images[0]?.file.arrayBuffer()).toEqual(
      new Uint8Array([137, 80, 78, 71]).buffer,
    );
    expect(lost).toMatchObject({ text: 'gone', state: 'failed', images: [] });
    // Still kept on the host, under the same id: nothing goes up again.
    expect(side.records.get(other)).toMatchObject({ waiting: [{ images: ['img1'] }, {}] });
    expect([...daemon.images.keys()]).toEqual(['img1']);
    forgetChat(other);
  });
});

describe('what the app tells around it', () => {
  it('counts the messages waiting to be sent, for the quit dialog', () => {
    daemon.say(HOST, { type: 'event', event: { kind: 'turn_start', turn: 't', session: SESSION } });
    enqueue(tabId, 'one', []);
    enqueue(tabId, 'two', []);
    expect(selectWaitingMessageCount(useChatStore.getState())).toBe(2);
  });

  it('names why a conversation stopped, an unknown reason as ended', () => {
    expect(hostEndedKey('instance_stopping')).toBe('chat.host.ended.instanceStopping');
    expect(hostEndedKey('nonsense')).toBe('chat.host.ended.exited');
  });
});
