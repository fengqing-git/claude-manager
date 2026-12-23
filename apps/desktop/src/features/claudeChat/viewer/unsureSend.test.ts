import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { toastQueue } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { sendDraft, sendMessage } from '../composerSend';
import { addDraftImages, readDraft, setDraftText } from '../draft/draftStore';
import { takeBack } from '../queue/waitingQueue';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost } from './daemonTestKit';
import { chatRef, DaemonLog, INSTANCE, START_MS } from './fixtures/daemonLog';
import { userBody } from './fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

type Command = { key: string; action: Record<string, unknown> };

const DROPPED = { code: 'disconnected', message: 'the connection was lost' };
const WORDS = 'fix the login';

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;
let images = 0;
/** What each `chat.command` answers next, in order; `done` once they run out. */
let replies: unknown[] = [];

const chat = () => useChatStore.getState().chats[tabId];
const keys = () => (fake.sent('chat.command') as Command[]).map((command) => command.key);
const notices = () =>
  chat()?.items.flatMap((item) => (item.kind === 'notice' ? [item.detail] : []));
const toasts = () => toastQueue.visibleToasts.length;

/** The connection is back: the tab's watch opens again, on the log as it stands. */
function comeBack(): void {
  fake.watch.end(DROPPED as never);
  fake.connect('connected');
  fake.watch.watching('main:tab').push('opened', log.opened());
}

/** Sends the box, on a connection that drops under it and stays away. */
async function sendIntoTheDrop(): Promise<string> {
  replies = [DROPPED, DROPPED];
  const sending = sendDraft(tabId);
  await vi.advanceTimersByTimeAsync(0);
  fake.connect('reconnecting');
  await vi.advanceTimersByTimeAsync(1500);
  return sending;
}

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'], now: START_MS });
  useChatStore.setState({ chats: {}, viewers: {} });
  replies = [];
  images = 0;
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.addImage', () => ({ id: `img-${++images}`, image: {} }))
    .answer('chat.command', () => {
      const next = replies.shift() ?? { outcome: 'done' };
      if ((next as { code?: string }).code) throw next;
      return next;
    });
  tabId = useTerminalStore.getState().openTab(4, 'claude', '/work', { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
  log = new DaemonLog();
  fake.watch.watching('main:tab').push('opened', log.opened());
  setDraftText(tabId, WORDS);
});

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
  for (const { key } of toastQueue.visibleToasts) toastQueue.close(key);
  vi.useRealTimers();
});

describe('a message the connection dropped under', () => {
  it('is in the box again, said to be unsure', async () => {
    expect(await sendIntoTheDrop()).toBe('kept');
    expect(readDraft(tabId).text).toBe(WORDS);
    expect(notices()).toEqual(['unsure']);
  });

  it('is said once, however often it is sent before the connection is back', async () => {
    await sendIntoTheDrop();
    for (let again = 0; again < 2; again++) {
      replies = [DROPPED, DROPPED];
      const sending = sendDraft(tabId);
      await vi.advanceTimersByTimeAsync(1500);
      expect(await sending).toBe('kept');
    }
    expect(notices()).toEqual(['unsure']);
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    comeBack();
    expect(readDraft(tabId).text).toBe('');
    expect(notices()).toEqual([]);
  });

  it('leaves the box once the conversation shows it, and what was typed since stays', async () => {
    await sendIntoTheDrop();
    setDraftText(tabId, `${WORDS}\nand run the tests`);
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    comeBack();
    expect(readDraft(tabId).text).toBe('and run the tests');
    expect(readDraft(tabId).unsure).toBeUndefined();
    expect(notices()).toEqual([]);
    expect(toasts()).toBe(1);
  });

  it('leaves the box once the queue has it, whatever it shows of it', async () => {
    await sendIntoTheDrop();
    log.setQueue([{ id: 'q1', key: keys()[0] ?? '', text: 'fix', images: [], isFailed: false }]);
    comeBack();
    expect(readDraft(tabId).text).toBe('');
    expect(notices()).toEqual([]);
  });

  it('leaves the box when it went on with others as one, or shows only later', async () => {
    await sendIntoTheDrop();
    log.setStatus({ state: 'replying' });
    comeBack();
    // On its way into the terminal: nothing says yet that it did not go.
    expect(notices()).toEqual(['unsure']);
    log.at(START_MS + 4000).add('user-1', userBody(`Look here\n\n${WORDS}`));
    fake.watch.push('events', log.batch());
    expect(readDraft(tabId).text).toBe('');
  });

  it('stays when changed, and is said to have gone', async () => {
    await sendIntoTheDrop();
    setDraftText(tabId, 'fix the sign-up');
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    comeBack();
    expect(readDraft(tabId)).toEqual({ text: 'fix the sign-up', images: [], files: [] });
    expect(notices()).toEqual([]);
    expect(toasts()).toBe(1);
  });

  it('did not go when it is not there, and goes again under its key', async () => {
    // The same words, said before it.
    log.at(START_MS - 1).add('user-1', userBody(WORDS));
    await sendIntoTheDrop();
    comeBack();
    expect(readDraft(tabId).text).toBe(WORDS);
    expect(notices()).toEqual(['disconnected']);
    expect(toasts()).toBe(0);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(new Set(keys()).size).toBe(1);
    expect(readDraft(tabId).text).toBe('');
    setDraftText(tabId, WORDS);
    await sendDraft(tabId);
    expect(new Set(keys()).size).toBe(2);
  });

  it('goes under a key of its own once anything in it changed', async () => {
    await sendIntoTheDrop();
    comeBack();
    setDraftText(tabId, `${WORDS} first`);
    await sendDraft(tabId);
    expect(new Set(keys()).size).toBe(2);
  });

  it('keeps its key with a picture, which goes up again', async () => {
    addDraftImages(tabId, [
      { id: 'shot', ext: 'png', preview: 'blob:shot', file: new Blob(['shot']) },
    ]);
    replies = [DROPPED, DROPPED];
    const first = sendDraft(tabId);
    // Its file is read meanwhile, which no fake clock moves.
    await vi.waitFor(() => expect(keys()).toHaveLength(1));
    await vi.advanceTimersByTimeAsync(1500);
    expect(await first).toBe('kept');
    expect(await sendDraft(tabId)).toBe('sent');
    expect(images).toBe(2);
    expect(new Set(keys()).size).toBe(1);
  });

  it('counts as sent when the conversation showed it before the connection went', async () => {
    replies = [DROPPED, DROPPED];
    const sending = sendDraft(tabId);
    log.at(START_MS + 200).add('user-1', userBody(WORDS));
    fake.watch.push('events', log.batch());
    await vi.advanceTimersByTimeAsync(1500);
    expect(await sending).toBe('sent');
    expect(readDraft(tabId).text).toBe('');
    expect(notices()).toEqual([]);
  });
});

describe('a message that surely did not go', () => {
  it('is said to be unsent when there was no connection to begin with', async () => {
    fake.connect('reconnecting');
    expect(await sendIntoTheDrop()).toBe('kept');
    expect(readDraft(tabId)).toEqual({ text: WORDS, images: [], files: [] });
    expect(notices()).toEqual(['disconnected']);
  });

  it('is what the daemon says of it once asked again', async () => {
    replies = [DROPPED, { code: 'busy', message: 'no', params: { reason: 'switching' } }];
    const sending = sendDraft(tabId);
    await vi.advanceTimersByTimeAsync(1500);
    expect(await sending).toBe('kept');
    expect(readDraft(tabId).unsure).toBeUndefined();
    expect(notices()).toEqual(['switching']);
  });

  it('is not looked for when it did not come from the box', async () => {
    replies = [DROPPED, DROPPED];
    const sending = sendMessage(tabId, '/config', []);
    await vi.advanceTimersByTimeAsync(1500);
    expect(await sending).toBe(false);
    expect(readDraft(tabId)).toEqual({ text: WORDS, images: [], files: [] });
    expect(notices()).toEqual(['disconnected']);
  });
});

describe('a message taken back as the connection dropped', () => {
  /** Asked for while it waited, on a connection that drops under that and comes back later. */
  async function takeBackIntoTheDrop(answer: unknown): Promise<void> {
    setDraftText(tabId, 'and run the tests');
    log.setQueue([{ id: 'q1', key: 'k1', text: WORDS, images: [], isFailed: false }]);
    fake.watch.push('events', log.batch());
    replies = [DROPPED, DROPPED, answer];
    takeBack(tabId, 'q1');
    await vi.advanceTimersByTimeAsync(0);
    fake.connect('reconnecting');
    await vi.advanceTimersByTimeAsync(1500);
    expect(readDraft(tabId).text).toBe('and run the tests');
    fake.connect('connected');
    await vi.advanceTimersByTimeAsync(0);
    expect(new Set(keys()).size).toBe(1);
  }

  it('is in the box once the daemon was asked again', async () => {
    await takeBackIntoTheDrop({ outcome: 'withdrawn', text: WORDS, images: [] });
    expect(readDraft(tabId).text).toBe(`${WORDS}\nand run the tests`);
    expect(chat()?.waiting).toEqual([]);
  });

  it('is in the list again when the daemon would not let it go', async () => {
    await takeBackIntoTheDrop({ code: 'not_found', message: 'gone' });
    expect(readDraft(tabId).text).toBe('and run the tests');
    expect(chat()?.waiting).toHaveLength(1);
  });
});
