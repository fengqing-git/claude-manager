import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { CardAsk, CardState, ChatControls, ItemBody, QueuedMessage } from '@/gen/proto';
import { toastQueue } from '@/ui/Toast';
import { answerQuestion, answerRequest, answerWithOption, stopTurn } from '../chatActions';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { MAX_PROMPT_CHARS } from '../composerFiles';
import { sendDraft, sendMessage } from '../composerSend';
import { readDraft, setDraftText } from '../draft/draftStore';
import { switchEffort } from '../effortSwitch';
import { cycleMode } from '../ModePicker';
import { switchMode } from '../modeControl';
import { switchModel } from '../modelSwitch';
import { approvePlan } from '../plan/planFollowUp';
import { discard, sendNow, takeBack } from '../queue/waitingQueue';
import { isUnusedTab } from '../unusedTab';
import { RETRY } from './chatContract';
import { answerInTerminal, answerSubSession } from './daemonCommands';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, HELLO, settle } from './daemonTestKit';
import { chatRef, DaemonLog, INSTANCE, iso, START_MS } from './fixtures/daemonLog';
import { DESKTOP } from './fixtures/desktopFrame';
import { MAX_QUEUE_PREVIEW_CHARS } from './limits';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

type Command = { key: string; action: Record<string, unknown>; viewer?: string };

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;
/** What each `chat.command` answers next, in order; `done` once they run out. */
let replies: unknown[] = [];

const chat = () => useChatStore.getState().chats[tabId];
const commands = () => fake.sent('chat.command') as Command[];
const actions = () => commands().map((command) => command.action);
const card = (ask: CardAsk): ItemBody => ({ kind: 'card', ask, state: { state: 'pending' } });
const push = () => fake.watch.push('events', log.batch());

beforeEach(async () => {
  useChatStore.setState({ chats: {}, viewers: {} });
  toastQueue.clear();
  replies = [];
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => {
      const next = replies.shift() ?? { outcome: 'done' };
      if (next instanceof Error || (next as { code?: string }).code) throw next;
      return next;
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

describe('sending', () => {
  it('hands the box to the daemon as one `send`, keyed, from this window', async () => {
    setDraftText(tabId, 'fix the login');
    expect(await sendDraft(tabId)).toBe('sent');
    expect(commands()[0]).toMatchObject({
      chat: chatRef(),
      viewer: 'main:tab',
      action: { kind: 'send', text: 'fix the login', images: [], when: 'queue' },
    });
    expect(commands()[0]?.key).toMatch(/^send-/);
    expect(readDraft(tabId).text).toBe('');
  });

  it('keeps its tab while the first message is on its way to the daemon', async () => {
    let answer: (value: unknown) => void = () => {};
    replies = [new Promise((resolve) => (answer = resolve))];
    setDraftText(tabId, 'fix the login');
    const sending = sendDraft(tabId);
    await settle();
    expect(chat()).toMatchObject({ hasDraft: false, waiting: [] });
    expect(isUnusedTab(tabId)).toBe(false);
    answer({ outcome: 'done' });
    expect(await sending).toBe('sent');
    expect(isUnusedTab(tabId)).toBe(true);
  });

  it('says queued while Claude works, and keeps the box when the queue is full', async () => {
    replies = [{ outcome: 'queued', position: 1 }];
    setDraftText(tabId, 'and then the tests');
    expect(await sendDraft(tabId)).toBe('queued');
    replies = [{ code: 'busy', message: 'full', params: { reason: 'queueFull' } }];
    setDraftText(tabId, 'one too many');
    expect(await sendDraft(tabId)).toBe('full');
    expect(readDraft(tabId).text).toBe('one too many');
  });

  it('says that the queue is full for a button too, not for what is sent on another’s behalf', async () => {
    const said = () => toastQueue.visibleToasts.map(({ content }) => content);
    const full = { code: 'busy', message: 'full', params: { reason: 'queueFull' } };
    replies = [full, full];
    expect(await sendMessage(tabId, 'go on', [], { isRelayed: true })).toBe(false);
    expect(said()).toEqual([]);
    expect(await sendMessage(tabId, 'go on', [])).toBe(false);
    expect(said()).toEqual([{ title: '等待中的訊息最多 20 則', tone: 'warn' }]);
    expect(chat()?.items).toEqual([]);
  });

  it('shows the terminal for a command that opens a screen there, once it went in', async () => {
    replies = [{ outcome: 'queued', position: 2 }];
    setDraftText(tabId, '/config');
    expect(await sendDraft(tabId)).toBe('queued');
    expect(chat()?.pane).toBe('chat');
    setDraftText(tabId, '/config');
    expect(await sendDraft(tabId)).toBe('sent');
    expect(chat()?.pane).toBe('terminal');
  });

  it('stays with the conversation for a command of the person’s own by a screen’s other name', async () => {
    const commands = [{ name: 'undo', description: 'Take back the last change' }];
    fake.watch.push('desktop', { ...DESKTOP, commands });
    setDraftText(tabId, '/undo');
    expect(await sendDraft(tabId)).toBe('sent');
    expect(chat()?.pane).toBe('chat');
    fake.watch.push('desktop', DESKTOP);
    setDraftText(tabId, '/undo');
    expect(await sendDraft(tabId)).toBe('sent');
    expect(chat()?.pane).toBe('terminal');
  });

  it('keeps the box and says why when a dialog in the terminal would take the message', async () => {
    replies = [{ code: 'busy', message: 'dialog', params: { reason: 'inTerminal' } }];
    setDraftText(tabId, 'go on');
    expect(await sendDraft(tabId)).toBe('kept');
    expect(readDraft(tabId).text).toBe('go on');
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'submit_blocked' });
  });

  it.each([
    ['busy', 'notReady', 'notReady'],
    ['busy', 'switching', 'switching'],
    ['invalid_request', 'ended', 'ended'],
    ['busy', 'notRunning', 'ended'],
    ['busy', 'unknown', ''],
  ])('keeps the box and says why when the daemon answers %s, %s', async (code, reason, detail) => {
    replies = [{ code, message: 'no', params: { reason } }];
    setDraftText(tabId, 'go on');
    expect(await sendDraft(tabId)).toBe('kept');
    expect(readDraft(tabId).text).toBe('go on');
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'notice',
      code: 'submit_failed',
      detail,
    });
  });

  it('sends now by stopping the turn: the daemon sends its queue when it ends', async () => {
    log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
    push();
    stopTurn(tabId);
    sendNow(tabId);
    await settle();
    expect(actions()).toEqual([{ kind: 'stop' }, { kind: 'stop' }]);
  });

  it('says a stop did not go while Claude is still shown at work', async () => {
    log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
    push();
    replies = [{ code: 'internal', message: 'no answer' }];
    stopTurn(tabId);
    await settle();
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'notice',
      code: 'submit_failed',
      detail: 'stop',
    });
  });

  it('says a stop did not go while a compaction runs with no turn', async () => {
    log.setStatus({ state: 'replying' });
    push();
    fake.watch.push('desktop', { ...DESKTOP, compactingSince: iso(START_MS) });
    replies = [{ code: 'internal', message: 'no answer' }];
    stopTurn(tabId);
    await settle();
    expect(chat()?.items.at(-1)).toMatchObject({ code: 'submit_failed', detail: 'stop' });
  });

  it('says nothing of a stop that did not go when there was nothing to stop', async () => {
    replies = [{ code: 'invalid_request', message: 'over', params: { reason: 'ended' } }];
    stopTurn(tabId);
    await settle();
    expect(chat()?.items).toEqual([]);
  });
});

describe('the waiting list', () => {
  const queued: QueuedMessage[] = [
    { id: 'q1', key: 'send-1', text: 'first', images: [], isFailed: false },
    { id: 'q2', key: 'send-2', text: 'second', images: [], isFailed: false },
  ];

  it('draws the daemon’s queue', () => {
    log.setQueue(queued);
    push();
    expect(chat()?.waiting.map((entry) => [entry.id, entry.text, entry.state])).toEqual([
      ['q1', 'first', 'waiting'],
      ['q2', 'second', 'waiting'],
    ]);
  });

  it('takes an entry back to the box at once, ahead of what is typed', async () => {
    log.setQueue(queued);
    push();
    setDraftText(tabId, 'typed');
    replies = [{ outcome: 'withdrawn', text: 'first', images: [] }];
    expect(takeBack(tabId, 'q1')).toBe(true);
    // Out of the list before the daemon says so.
    expect(chat()?.waiting.map((entry) => entry.id)).toEqual(['q2']);
    await vi.waitFor(() => expect(readDraft(tabId).text).toBe('first\ntyped'));
    expect(actions()).toEqual([{ kind: 'unqueue', entry: 'q1', isBackToBox: true }]);
    log.setQueue(queued.slice(1));
    push();
    expect(chat()?.waiting.map((entry) => entry.id)).toEqual(['q2']);
  });

  it('takes a long entry back whole, though both are more than one message may hold', async () => {
    const text = 'a'.repeat(3_000);
    const typed = 'x'.repeat(MAX_PROMPT_CHARS - 1);
    const listed = { key: 'phone-1', text: text.slice(0, MAX_QUEUE_PREVIEW_CHARS), images: [] };
    log.setQueue([{ id: 'q1', isFailed: false, ...listed }]);
    push();
    setDraftText(tabId, typed);
    replies = [{ outcome: 'withdrawn', text, images: [] }];
    expect(takeBack(tabId, 'q1')).toBe(true);
    const isWhole = () => readDraft(tabId).text === `${text}\n${typed}`;
    await vi.waitFor(() => expect(isWhole()).toBe(true));
    expect(await sendDraft(tabId)).toBe('kept');
    expect(isWhole()).toBe(true);
    expect(actions().map(({ kind }) => kind)).toEqual(['unqueue']);
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'message_too_long' });
    setDraftText(tabId, text);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(actions().at(-1)).toMatchObject({ kind: 'send', text });
  });

  it('keeps its tab while an entry is on its way back to the box', async () => {
    log.setQueue(queued.slice(0, 1));
    push();
    let answer: (value: unknown) => void = () => {};
    replies = [new Promise((resolve) => (answer = resolve))];
    takeBack(tabId, 'q1');
    log.setQueue([]);
    push();
    expect(chat()).toMatchObject({ hasDraft: false, waiting: [] });
    expect(isUnusedTab(tabId)).toBe(false);
    answer({ outcome: 'withdrawn', text: 'first', images: [] });
    await vi.waitFor(() => expect(readDraft(tabId).text).toBe('first'));
    expect(isUnusedTab(tabId)).toBe(false);
  });

  it('deletes an entry, and shows it again if the daemon would not let it go', async () => {
    log.setQueue(queued);
    push();
    replies = [{ code: 'not_found', message: 'gone' }];
    discard(tabId, 'q2');
    expect(chat()?.waiting.map((entry) => entry.id)).toEqual(['q1']);
    await vi.waitFor(() => expect(chat()?.waiting.map((entry) => entry.id)).toEqual(['q1', 'q2']));
    expect(actions()).toEqual([{ kind: 'unqueue', entry: 'q2', isBackToBox: false }]);
  });
});

describe('a message that did not go in', () => {
  const failed: QueuedMessage[] = [
    { id: 'q1', key: 'send-1', text: 'look', images: [], isFailed: true },
  ];

  /** The tab anew, on a daemon whose `chat.hello` lists `retry` too. */
  async function reopenWithRetry(): Promise<void> {
    forgetChat(tabId);
    releaseChatHost(tabId);
    useTerminalStore.getState().closeTab(tabId);
    fake.answer('chat.hello', () => ({ ...HELLO, capabilities: [...HELLO.capabilities, RETRY] }));
    tabId = useTerminalStore.getState().openTab(4, 'claude', '/work', { chat: true });
    await startDaemonTab(tabId, fake as never, freshHost('h2', INSTANCE), {});
    log = new DaemonLog();
    fake.watch.watching('main:tab').push('opened', log.opened());
  }

  const showFailed = () => {
    log.setQueue(failed);
    push();
  };

  it('is sent again by send now with nothing typed', async () => {
    await reopenWithRetry();
    showFailed();
    sendNow(tabId);
    expect(await sendDraft(tabId, { now: true })).toBe('empty');
    await settle();
    expect(actions()).toEqual([{ kind: 'retry' }, { kind: 'retry' }]);
  });

  it('is sent again while a turn runs too, whose end sends it', async () => {
    await reopenWithRetry();
    log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
    showFailed();
    sendNow(tabId);
    await settle();
    expect(actions()).toEqual([{ kind: 'retry' }]);
    // A command that went past it stands before it.
    const command = { id: 'q0', key: 'send-0', text: '/context', images: [], isFailed: false };
    log.setQueue([command, ...failed]);
    push();
    sendNow(tabId);
    await settle();
    expect(actions()).toEqual([{ kind: 'retry' }, { kind: 'retry' }]);
  });

  it('may only wait, with no turn left whose end would send it, and goes the same way', async () => {
    await reopenWithRetry();
    log.setQueue(failed.map((entry) => ({ ...entry, isFailed: false })));
    push();
    sendNow(tabId);
    await settle();
    expect(actions()).toEqual([{ kind: 'retry' }]);
  });

  it('goes once a compaction is over that runs with no turn, which send now stops', async () => {
    await reopenWithRetry();
    log.setQueue(failed.map((entry) => ({ ...entry, isFailed: false })));
    log.setStatus({ state: 'replying' });
    push();
    fake.watch.push('desktop', { ...DESKTOP, compactingSince: iso(START_MS) });
    sendNow(tabId);
    await settle();
    expect(actions()).toEqual([{ kind: 'stop' }]);
  });

  it('is left as it is by a daemon that does not take `retry`', async () => {
    showFailed();
    sendNow(tabId);
    await settle();
    expect(actions()).toEqual([]);
  });

  it('says why when a dialog in the terminal keeps it from going', async () => {
    await reopenWithRetry();
    showFailed();
    replies = [{ code: 'busy', message: 'dialog', params: { reason: 'inTerminal' } }];
    sendNow(tabId);
    await vi.waitFor(() =>
      expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'submit_blocked' }),
    );
  });
});

describe('cards', () => {
  const permission: CardAsk = {
    kind: 'permission',
    tool: 'Bash',
    subject: 'pnpm test',
    options: [{ index: 1, kind: 'rule', scope: 'local', subjects: ['Bash(pnpm test)'] }],
    detail: 'pnpm test',
  };

  it('answers a permission, with one of its options or with a reason not to', async () => {
    log.add('request-p1', card(permission));
    log.add('request-p2', card(permission));
    push();
    answerWithOption(
      tabId,
      'request-p1',
      { index: 1, kind: 'rule', scope: 'local', subjects: ['Bash(pnpm test)'], file: null },
      'Always',
    );
    // The card leaves the stack at once.
    expect(chat()?.items.find((item) => item.id === 'request-p1')).toMatchObject({
      state: 'allowed',
      summary: 'Always',
    });
    answerRequest(tabId, 'request-p2', 'deny', 'not now');
    await settle();
    expect(actions()).toEqual([
      {
        kind: 'answer',
        card: 'request-p1',
        answer: { kind: 'permission', decision: 'allow', option: 1 },
      },
      {
        kind: 'answer',
        card: 'request-p2',
        answer: { kind: 'permission', decision: 'deny', note: 'not now' },
      },
    ]);
  });

  it('answers questions in their order, options apart from the person’s own words', async () => {
    log.add(
      'request-q',
      card({
        kind: 'question',
        questions: [
          { text: 'Which?', options: [{ label: 'A' }, { label: 'B, C' }], isMulti: true },
          { text: 'Why?', options: [{ label: 'Speed' }, { label: 'Cost' }], isMulti: false },
        ],
      }),
    );
    push();
    answerQuestion(tabId, 'request-q', { 'Which?': 'A, B, C, my own', 'Why?': 'Cost' });
    await settle();
    expect(actions()[0]).toEqual({
      kind: 'answer',
      card: 'request-q',
      answer: {
        kind: 'question',
        answers: [{ labels: ['A', 'B, C'], other: 'my own' }, { labels: ['Cost'] }],
      },
    });
  });

  it('approves a plan with the mode the work goes on in, or keeps planning', async () => {
    // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
    log.add('request-plan', card({ kind: 'planReview', plan: '1. Do it', then: ['auto'] }));
    push();
    approvePlan(tabId, 'request-plan', 'auto');
    await settle();
    expect(actions()[0]).toEqual({
      kind: 'answer',
      card: 'request-plan',
      // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
      answer: { kind: 'plan', decision: { kind: 'approve', then: 'auto' } },
    });
  });

  it('shows what was written on a plan at once, as the daemon will', () => {
    // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
    log.add('request-plan', card({ kind: 'planReview', plan: '1. Do it', then: ['auto'] }));
    push();
    const kept = { state: 'denied', summary: 'Test it first' };
    answerRequest(tabId, 'request-plan', 'deny', kept.summary);
    expect(chat()?.items[0]).toMatchObject(kept);
    log.change('request-plan', (body) => ({
      ...(body as Extract<ItemBody, { kind: 'card' }>),
      state: {
        state: 'answered',
        answer: { kind: 'plan', decision: { kind: 'keepPlanning', note: kept.summary } },
        by: 'desktop',
        at: iso(START_MS),
      },
    }));
    push();
    expect(chat()?.items[0]).toMatchObject(kept);
  });

  it('says an answer to a card that waited too long went nowhere, and why', async () => {
    log.add('request-p1', card(permission));
    log.add('request-p2', card(permission));
    push();
    replies = [
      { code: 'busy', message: 'moved', params: { reason: 'expired' } },
      { code: 'busy', message: 'dialog', params: { reason: 'inTerminal' } },
    ];
    answerRequest(tabId, 'request-p1', 'allow');
    await settle();
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'answer_expired' });
    answerRequest(tabId, 'request-p2', 'allow');
    await settle();
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'notice',
      code: 'submit_failed',
      detail: 'answer',
    });
    // The card that moved shows so once the daemon says it did.
    log.change('request-p1', (body) =>
      body.kind === 'card' ? { ...body, state: { state: 'inTerminal', isExpired: true } } : body,
    );
    push();
    expect(chat()?.items.find((item) => item.id === 'request-p1')).toMatchObject({
      state: 'moved',
      isExpired: true,
    });
  });

  it('shows the answer another viewer gave first, and drops its own guess', async () => {
    log.add('request-p1', card(permission));
    push();
    replies = [{ outcome: 'alreadyAnswered', item: log.item('request-p1') }];
    answerRequest(tabId, 'request-p1', 'deny');
    expect(chat()?.items[0]).toMatchObject({ state: 'denied' });
    log.change('request-p1', (body) => ({
      ...(body as Extract<ItemBody, { kind: 'card' }>),
      state: {
        state: 'answered',
        answer: { kind: 'permission', decision: 'allow' },
        by: 'phone',
        at: iso(START_MS),
        viewer: { id: 'phone-1', name: 'Zoe’s iPhone' },
      },
    }));
    push();
    expect(chat()?.items[0]).toMatchObject({ kind: 'request', state: 'allowed' });
    expect(useChatStore.getState().viewers[tabId]?.answering).toEqual({});
  });

  describe('says what became of a card another viewer dealt with first', () => {
    const said = () => toastQueue.visibleToasts.map(({ content }) => content.title);
    const questions: CardAsk = {
      kind: 'question',
      questions: [
        { text: 'Why?', options: [{ label: 'Speed' }, { label: 'Cost' }], isMulti: false },
      ],
    };
    const by = { by: 'phone', at: iso(START_MS), viewer: { id: 'phone-1' } } as const;

    /** The daemon had `state` for the card already when this window's answer came. */
    async function late(ask: CardAsk, state: CardState, answer: () => void) {
      log.add('request-1', card(ask));
      push();
      replies = [
        {
          outcome: 'alreadyAnswered',
          item: { ...log.item('request-1'), body: { kind: 'card', ask, state } },
        },
      ];
      const before = commands().length;
      answer();
      await settle();
      expect(commands()).toHaveLength(before + 1);
      return said();
    }
    const allowed: CardState = {
      state: 'answered',
      answer: { kind: 'permission', decision: 'allow' },
      ...by,
    };

    it('when it is not what was pressed here', async () => {
      const deny = () => answerRequest(tabId, 'request-1', 'deny');
      expect(await late(permission, allowed, deny)).toEqual(['已在別處回答：允許']);
    });

    it('and nothing when both come to the same', async () => {
      const allow = () => answerRequest(tabId, 'request-1', 'allow');
      expect(await late(permission, allowed, allow)).toEqual([]);
    });

    const always = () =>
      answerWithOption(
        tabId,
        'request-1',
        { index: 1, kind: 'rule', scope: 'local', subjects: ['Bash(pnpm test)'], file: null },
        'Always',
      );

    it('when only the one here was to last', async () => {
      expect(await late(permission, allowed, always)).toEqual(['已在別處回答：允許']);
      toastQueue.clear();
      const same: CardState = {
        state: 'answered',
        answer: { kind: 'permission', decision: 'allow', option: 1 },
        ...by,
      };
      expect(await late(permission, same, always)).toEqual([]);
      const allow = () => answerRequest(tabId, 'request-1', 'allow');
      expect(await late(permission, same, allow)).toEqual([]);
      const session = () => answerRequest(tabId, 'request-1', 'allow_session');
      expect(await late(permission, allowed, session)).toEqual(['已在別處回答：允許']);
    });

    it('and nothing of an option known by its words alone', async () => {
      const learned: CardState = { ...allowed, by: 'desktop', label: 'Always' };
      expect(await late(permission, learned, always)).toEqual([]);
    });

    it('and nothing while a sub-session it starts is on its way', async () => {
      const start: CardAsk = {
        kind: 'subSession',
        title: 'Fix the tests',
        prompt: 'Fix them',
      };
      const go = () => answerSubSession(tabId, 'request-1', true);
      expect(await late(start, { state: 'pending' }, go)).toEqual([]);
    });

    it('when what was written here went nowhere, though both said no', async () => {
      const denied: CardState = {
        state: 'answered',
        answer: { kind: 'permission', decision: 'deny' },
        ...by,
      };
      const deny = () => answerRequest(tabId, 'request-1', 'deny', 'use pnpm');
      expect(await late(permission, denied, deny)).toEqual(['已在別處回答：拒絕']);
    });

    it('with the option picked there', async () => {
      const picked: CardState = {
        state: 'answered',
        answer: { kind: 'question', answers: [{ labels: ['Speed'] }] },
        ...by,
      };
      const cost = () => answerQuestion(tabId, 'request-1', { 'Why?': 'Cost' });
      expect(await late(questions, picked, cost)).toEqual(['已在別處回答：Speed']);
    });

    it('when nobody answered it, or it moved to the terminal', async () => {
      const allow = () => answerRequest(tabId, 'request-1', 'allow');
      expect(await late(permission, { state: 'cancelled' }, allow)).toEqual([
        '這張卡片已經處理過了，你的回答沒有用上',
      ]);
      toastQueue.clear();
      expect(await late(permission, { state: 'inTerminal' }, allow)).toEqual([
        '這個問題已轉到電腦的終端機，你的回答沒有送出。請在這段對話的終端機回答。',
      ]);
    });

    it('and nothing when it waits in the terminal, where this window sent it too', async () => {
      const there = () => answerInTerminal(tabId, 'request-1');
      expect(await late(questions, { state: 'inTerminal' }, there)).toEqual([]);
    });
  });
});

describe('switches', () => {
  it('switches the mode and the model through the daemon, done once it shows them', async () => {
    const mode = switchMode(tabId, 'acceptEdits');
    await settle();
    log.setControls({ mode: 'acceptEdits' });
    push();
    expect(await mode).toBe('done');
    const model = switchModel(tabId, 'sonnet');
    await settle();
    log.setControls({ model: 'claude-sonnet-5-5' });
    push();
    expect(await model).toEqual({ status: 'done' });
    expect(actions()).toEqual([
      { kind: 'setMode', mode: 'acceptEdits', confirmDangerous: false },
      { kind: 'setModel', model: 'sonnet' },
    ]);
  });

  describe('to another model', () => {
    const REFUSED = { status: 'failed', refusal: null };

    /** On Opus 5.5 while `opus` stands for 5.6: asks for `model`, which the daemon takes up. */
    async function ask(model: string, controls: Partial<ChatControls> = {}) {
      const models = [{ id: 'opus', label: 'Opus 5.6', model: 'claude-opus-5-6' }];
      log.setControls({ model: 'claude-opus-5-5', models, ...controls });
      push();
      const answered = vi.fn();
      const result = switchModel(tabId, model);
      void result.then(answered);
      await settle();
      log.setControls({ switching: { model } });
      push();
      await settle();
      expect(chat()?.switchingModel).toBe(model);
      expect(answered).not.toHaveBeenCalled();
      return result;
    }
    /** The CLI answered: the switch is over. */
    const answer = (controls: Partial<ChatControls> = {}) => {
      log.setControls({ ...controls, switching: undefined });
      push();
    };

    it('is done once the model its row stands for is in force, not while an earlier one is', async () => {
      const result = ask('opus');
      await settle(40);
      answer({ model: 'claude-opus-5-6' });
      expect(await result).toEqual({ status: 'done' });
    });

    it('is refused at once when it is over and changed nothing', async () => {
      for (const model of ['claude-saga-9', 'opusplan']) {
        const result = ask(model);
        await settle(40);
        answer();
        expect(await result, model).toEqual(REFUSED);
        expect(chat()).toMatchObject({ model: 'claude-opus-5-5', switchingModel: null });
      }
    });

    it('is refused when a Claude Code older than the list keeps the earlier one of the family', async () => {
      const result = ask('opus');
      await settle(40);
      // The CLI took the word, so the daemon holds it for the pick.
      answer({ pickedModel: 'opus' });
      expect(await result).toEqual(REFUSED);
      expect(chat()).toMatchObject({ model: 'claude-opus-5-5', pickedModel: 'opus' });
    });

    it('takes a word for the model it brought, whatever that is called', async () => {
      const result = ask('best');
      await settle(40);
      answer({ model: 'claude-sonnet-5-6' });
      expect(await result).toEqual({ status: 'done' });
    });

    describe('goes for `opusplan` by whether the CLI took it', () => {
      /** The CLI lists it by the one it stands for while nothing is planned. */
      const models = [{ id: 'opusplan', label: 'Opus Plan Mode', model: 'claude-sonnet-5-6' }];

      it('though in plan mode Opus goes on', async () => {
        const result = ask('opusplan', { mode: 'plan', models });
        await settle(40);
        answer({ pickedModel: 'opusplan' });
        expect(await result).toEqual({ status: 'done' });
        expect(chat()?.model).toBe('claude-opus-5-5');
      });

      it.each(['claude-sonnet-5-6', 'claude-opus-5-5'])(
        'and not by the model that runs, when it was not taken: %s',
        async (model) => {
          const result = ask('opusplan', { model, models });
          await settle(40);
          answer({ model: 'claude-sonnet-5-6' });
          expect(await result).toEqual(REFUSED);
        },
      );
    });

    it('takes a word for the model that runs already, once the daemon holds it for the pick', async () => {
      for (const word of ['default', 'best', 'opusplan']) {
        const result = ask(word);
        await settle(40);
        answer({ pickedModel: word });
        expect(await result, word).toEqual({ status: 'done' });
        expect(chat()?.model).toBe('claude-opus-5-5');
      }
    });

    it('is not confirmed, rather than refused, when the daemon only stops waiting for it', async () => {
      vi.useFakeTimers();
      try {
        const result = ask('claude-saga-9');
        await vi.advanceTimersByTimeAsync(30_000);
        answer();
        expect(await result).toEqual({ status: 'unconfirmed' });
      } finally {
        vi.useRealTimers();
      }
    });
  });

  it('says at once whether the CLI set the effort', async () => {
    for (const [answer, expected] of [
      [{ effort: 'max' }, { status: 'done' }],
      [{}, { status: 'failed', refusal: null }],
    ] as const) {
      log.setControls({ effort: 'high' });
      push();
      const result = switchEffort(tabId, 'max');
      await settle();
      log.setControls({ switching: { effort: 'max' } });
      push();
      await settle();
      expect(chat()?.switchingEffort).toBe('max');
      log.setControls({ ...answer, switching: undefined });
      push();
      expect(await result).toEqual(expected);
    }
  });

  it('waits for full access through the relaunch, and takes no other switch meanwhile', async () => {
    const mode = switchMode(tabId, 'bypass');
    await settle();
    log.setControls({ switching: { mode: 'bypass' } });
    push();
    await settle();
    expect(chat()?.switchingMode).toBe('bypass');
    expect(await switchMode(tabId, 'default')).toBe('switching');
    log.setControls({ mode: 'bypass', switching: undefined });
    push();
    expect(await mode).toBe('done');
    expect(chat()).toMatchObject({ mode: 'bypass', switchingMode: null });
    expect(actions()).toEqual([{ kind: 'setMode', mode: 'bypass', confirmDangerous: true }]);
  });

  it('is not told that leaving full access failed while the daemon still waits to start it', async () => {
    log.setControls({ mode: 'bypass' });
    push();
    await settle();
    vi.useFakeTimers();
    try {
      let told: unknown = 'nothing yet';
      const pressed = cycleMode(tabId).then((problem) => (told = problem));
      await vi.advanceTimersByTimeAsync(0);
      log.setControls({ switching: { mode: 'default' } });
      push();
      // The account's conversations are still being moved to this computer.
      await vi.advanceTimersByTimeAsync(1_200_000);
      expect(told).toBe('nothing yet');
      expect(chat()?.switchingMode).toBe('default');
      log.setControls({ mode: 'default', switching: undefined });
      push();
      await pressed;
      expect(told).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it('says a relaunch failed once the daemon went back to the mode before', async () => {
    const mode = switchMode(tabId, 'bypass');
    await settle();
    log.setControls({ switching: { mode: 'bypass' } });
    push();
    await settle();
    log.add('n1', {
      kind: 'notice',
      code: 'mode_switch_failed',
      params: { detail: 'bypass' },
    });
    log.setControls({ switching: { mode: 'default' } });
    push();
    await settle();
    log.setControls({ mode: 'default', switching: undefined });
    push();
    expect(await mode).toBe('failed');
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'notice',
      code: 'mode_switch_failed',
      detail: 'bypass',
    });
  });

  it('steps on from where a walk heads when Shift+Tab is pressed again', async () => {
    const first = cycleMode(tabId);
    const second = cycleMode(tabId);
    await settle();
    expect(actions()).toEqual([
      { kind: 'setMode', mode: 'acceptEdits', confirmDangerous: false },
      { kind: 'setMode', mode: 'plan', confirmDangerous: false },
    ]);
    log.setControls({ switching: { mode: 'plan' } });
    push();
    await settle();
    log.setControls({ mode: 'plan', switching: undefined });
    push();
    expect(await Promise.all([first, second])).toEqual([null, null]);
    expect(chat()?.mode).toBe('plan');
  });

  it('takes a mode the CLI stepped over for a step, not for a failure', async () => {
    log.setControls({ mode: 'plan' });
    push();
    await settle();
    const pressed = cycleMode(tabId);
    await settle();
    log.setControls({ switching: { mode: 'auto' } });
    push();
    await settle();
    log.setControls({ mode: 'default', switching: undefined });
    push();
    expect(await pressed).toBeNull();
    expect(actions()).toEqual([{ kind: 'setMode', mode: 'auto', confirmDangerous: false }]);
  });

  it('forgets what it headed for when a later press was refused', async () => {
    let refuse: (error: unknown) => void = () => {};
    replies = [{ outcome: 'done' }, new Promise((_, reject) => (refuse = reject))];
    void cycleMode(tabId);
    await settle();
    log.setControls({ switching: { mode: 'acceptEdits' } });
    push();
    await settle();
    const second = cycleMode(tabId);
    await settle();
    // Anything the chat shows meanwhile lets the first call conclude.
    log.add('n3', { kind: 'notice', code: 'events_lost', params: {} });
    push();
    await settle();
    refuse({ code: 'busy', message: 'asking', params: { reason: 'inTerminal' } });
    expect(await second).toBe('chat.mode.asking');
    log.setControls({ mode: 'default', switching: undefined });
    push();
    await settle();
    void cycleMode(tabId);
    await settle();
    expect(actions().map((action) => action.mode)).toEqual(['acceptEdits', 'plan', 'acceptEdits']);
  });

  it('says why a mode switch did not go', async () => {
    replies = [
      { code: 'busy', message: 'asking', params: { reason: 'inTerminal' } },
      { code: 'busy', message: 'working', params: { reason: 'working' } },
      { code: 'busy', message: 'early', params: { reason: 'notReady' } },
    ];
    expect(await cycleMode(tabId)).toBe('chat.mode.asking');
    expect(await switchMode(tabId, 'bypass')).toBe('busy');
    expect(await cycleMode(tabId)).toBe('chat.mode.failed');
    // A refused switch is not one the tab is heading for.
    expect(actions().map((action) => action.mode)).toEqual([
      'acceptEdits',
      'bypass',
      'acceptEdits',
    ]);
  });

  it('says the other sign-in would not start, in a row of its own', async () => {
    log.add('n2', { kind: 'notice', code: 'engine_switch_failed', params: {} });
    push();
    await settle();
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'engine_switch_failed' });
  });
});
