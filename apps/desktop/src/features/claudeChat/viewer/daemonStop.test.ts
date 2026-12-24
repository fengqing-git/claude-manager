import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatImage, ItemBody, QueuedMessage } from '@/gen/proto';
import { stopTurn } from '../chatActions';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { MAX_IMAGES } from '../composerFiles';
import { sendDraft } from '../composerSend';
import { addDraftImages, readDraft, setDraftText } from '../draft/draftStore';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, settle } from './daemonTestKit';
import { chatRef, DaemonLog, INSTANCE, iso, START_MS } from './fixtures/daemonLog';
import { DESKTOP } from './fixtures/desktopFrame';
import { userBody } from './fixtures/messages';
import { MAX_QUEUE_PREVIEW_CHARS } from './limits';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

type Command = { action: Record<string, unknown> };
type UserBody = Extract<ItemBody, { kind: 'user' }>;

const WORDS = 'fix the login';
const PLUGIN_WORDS = '[Message from plugin “Notes”, which the person installed] new note';

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;
/** What each `unqueue` answers next, in order. */
let withdrawn: string[] = [];

const chat = () => useChatStore.getState().chats[tabId];
const box = () => readDraft(tabId).text;
const actions = () => (fake.sent('chat.command') as Command[]).map(({ action }) => action);
const push = () => fake.watch.push('events', log.batch());
const entry = (id: string, text: string, isFailed = false): QueuedMessage => ({
  id,
  key: id,
  text,
  images: [],
  isFailed,
});
const picture = (id: string): ChatImage => ({
  id,
  mediaType: 'image/png',
  bytes: 3,
  thumbnail: 'eA==',
});

beforeEach(async () => {
  useChatStore.setState({ chats: {}, viewers: {} });
  withdrawn = [];
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.image', () => ({ mediaType: 'image/png', data: btoa('png') }))
    .answer('chat.command', (params) => {
      if ((params as Command).action.kind !== 'unqueue') return { outcome: 'done' };
      return { outcome: 'withdrawn', text: withdrawn.shift() ?? '', images: [] };
    });
  tabId = useTerminalStore.getState().openTab(4, 'claude', '/work', { chat: true });
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
  log = new DaemonLog();
  fake.watch.watching('main:tab').push('opened', log.opened());
});

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
});

function startTurn(): void {
  log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
}

function endTurn({ isStopped = true } = {}): void {
  if (isStopped) log.add('notice-1', { kind: 'notice', code: 'turn_stopped', params: {} });
  log.add('summary-1', { kind: 'turnEnd', reason: isStopped ? 'stopped' : 'done', files: [] });
  log.setStatus({ state: 'idle' }, ['turnStartedAt']);
  push();
}

it('brings back nothing when only a compaction is stopped, not even a message stopped before', async () => {
  log.add('user-1', userBody(WORDS));
  log.add('notice-1', { kind: 'notice', code: 'turn_stopped', params: {} });
  log.setQueue([entry('q1', 'then the tests')]);
  log.setStatus({ state: 'replying' });
  push();
  fake.watch.push('desktop', { ...DESKTOP, compactingSince: iso(START_MS) });
  stopTurn(tabId);
  log.setStatus({ state: 'idle' });
  push();
  await settle(12);
  expect(actions()).toEqual([{ kind: 'stop' }]);
  expect(box()).toBe('');
});

describe('a stop before the turn began', () => {
  beforeEach(() => {
    log.setQueue([entry('q2', 'then the tests')]);
    log.setStatus({ state: 'replying' });
    push();
  });

  it('puts all that waits back in the box, ahead of what was typed since', async () => {
    withdrawn = [WORDS, 'then the tests'];
    stopTurn(tabId);
    await settle();
    setDraftText(tabId, 'and run it');
    log.setQueue([entry('q1', WORDS, true), entry('q2', 'then the tests')]);
    log.setStatus({ state: 'idle' });
    push();
    await vi.waitFor(() => expect(box()).toBe(`${WORDS}\nthen the tests\nand run it`));
    expect(actions()).toEqual([
      { kind: 'stop' },
      { kind: 'unqueue', entry: 'q1', isBackToBox: true },
      { kind: 'unqueue', entry: 'q2', isBackToBox: true },
    ]);
    expect(chat()?.waiting).toEqual([]);
  });

  it('puts back more than one message may hold, which goes once it is shortened', async () => {
    const messages = ['a', 'b', 'c'].map((letter) => letter.repeat(90_000));
    withdrawn = [...messages];
    stopTurn(tabId);
    log.setQueue(
      messages.map((text, at) => entry(`q${at}`, text.slice(0, MAX_QUEUE_PREVIEW_CHARS), at === 0)),
    );
    log.setStatus({ state: 'idle' });
    push();
    const whole = messages.join('\n');
    const isBox = (text: string) => box() === text;
    await vi.waitFor(() => expect(isBox(whole)).toBe(true));
    expect(chat()?.waiting).toEqual([]);

    const sent = () => actions().filter(({ kind }) => kind === 'send');
    expect(await sendDraft(tabId)).toBe('kept');
    expect(sent()).toEqual([]);
    expect(isBox(whole)).toBe(true);
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'message_too_long' });

    setDraftText(tabId, whole.slice(0, -1));
    expect(isBox(whole.slice(0, -1))).toBe(true);
    const short = messages.slice(0, 2).join('\n');
    setDraftText(tabId, short);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(sent().map(({ text }) => text === short)).toEqual([true]);
    expect(box()).toBe('');
  });

  it('leaves what is not the person’s in the list', async () => {
    withdrawn = [WORDS];
    stopTurn(tabId);
    log.setQueue([
      entry('q1', WORDS, true),
      entry('q2', PLUGIN_WORDS.slice(0, 40)),
      entry('q3', '[Sub-session update] “Docs” is done'),
    ]);
    log.setStatus({ state: 'idle' });
    push();
    await vi.waitFor(() => expect(box()).toBe(WORDS));
    expect(chat()?.waiting.map(({ id }) => id)).toEqual(['q2', 'q3']);
  });

  it('brings back the message Claude Code had, and what waited behind it after that', async () => {
    withdrawn = ['then the tests'];
    stopTurn(tabId);
    stopTurn(tabId);
    log.setQueue([entry('q2', 'then the tests', true)]);
    push();
    log.add('user-1', userBody(WORDS));
    startTurn();
    push();
    await vi.waitFor(() => expect(box()).toBe('then the tests'));
    endTurn();
    await vi.waitFor(() => expect(box()).toBe(`${WORDS}\nthen the tests`));
    expect(actions().filter(({ kind }) => kind === 'unqueue')).toHaveLength(1);
  });

  it('takes back nothing that only failed later', async () => {
    stopTurn(tabId);
    log.setQueue([]);
    log.add('user-1', userBody(WORDS));
    startTurn();
    push();
    await settle();
    log.add('text-1', { kind: 'assistant', text: 'Sure', isStreaming: false });
    log.setQueue([entry('q3', 'the next one', true)]);
    endTurn();
    await settle();
    expect(actions()).toEqual([{ kind: 'stop' }]);
    expect(chat()?.waiting).toHaveLength(1);
    expect(box()).toBe('');
  });
});

describe('a message stopped before Claude answered it', () => {
  const said = (body: Partial<UserBody> = {}): void => {
    log.add('user-0', userBody('an earlier one'));
    log.add('text-0', { kind: 'assistant', text: 'Done', isStreaming: false });
    log.add('user-1', { ...userBody(WORDS), ...body } as UserBody);
    startTurn();
    push();
  };

  it('is in the box again with its picture, ahead of what is typed', async () => {
    said({ images: [picture('i1')] });
    setDraftText(tabId, 'and run it');
    stopTurn(tabId);
    stopTurn(tabId);
    endTurn();
    await vi.waitFor(() => expect(box()).toBe(`${WORDS}\nand run it`));
    expect(readDraft(tabId).images).toHaveLength(1);
    await settle();
    expect(box()).toBe(`${WORDS}\nand run it`);
  });

  it('is there again when Claude had only thought about it', async () => {
    said();
    log.add('thinking-1', { kind: 'thinking', text: 'Hm', isStreaming: false });
    push();
    stopTurn(tabId);
    endTurn();
    await vi.waitFor(() => expect(box()).toBe(WORDS));
  });

  it.each<[string, () => void]>([
    [
      'Claude had begun to answer',
      () => {
        said();
        log.add('text-1', { kind: 'assistant', text: 'Sure', isStreaming: false });
      },
    ],
    [
      'Claude had begun to work',
      () => {
        said();
        const call = { call: 't1', name: 'Bash', category: 'command', group: 'g1' } as const;
        log.add('tool-1', { kind: 'tool', ...call, state: 'running', isBlocked: false });
      },
    ],
    ['it was a sub-session’s report', () => said({ isReport: true })],
    ['Claude Code sent it by itself', () => said({ isAutomatic: true })],
    ['a plugin sent it', () => said({ text: PLUGIN_WORDS })],
    ['only its start is here', () => said({ textTotal: 90_000 })],
    ['a picture it names is not here', () => said({ text: 'see [Image #1]' })],
  ])('stays where it is when %s', async (_, play) => {
    play();
    push();
    stopTurn(tabId);
    endTurn();
    await settle(12);
    expect(box()).toBe('');
  });

  it('stays where it is when the turn ended by itself', async () => {
    said();
    stopTurn(tabId);
    endTurn({ isStopped: false });
    await settle(12);
    expect(box()).toBe('');
  });

  it('stays where it is when its pictures do not fit beside those in the box', async () => {
    said({ images: Array.from({ length: MAX_IMAGES }, (_, at) => picture(`i${at}`)) });
    const file = new File(['x'], 'held.png', { type: 'image/png' });
    addDraftImages(tabId, [{ id: 'held', ext: 'png', preview: '', file }]);
    stopTurn(tabId);
    endTurn();
    await settle(12);
    expect(box()).toBe('');
    expect(readDraft(tabId).images.map(({ id }) => id)).toEqual(['held']);
  });
});
