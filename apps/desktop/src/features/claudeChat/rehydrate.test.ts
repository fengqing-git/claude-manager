import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { fillPrompt, forgetChat, startChatBridge } from './bridgeSession';
import type { ChatState } from './chatModel';
import { useChatStore } from './chatStore';
import { CHAT_PROTOCOL } from './cliSupport';
import { sendDraft } from './composerSend';
import { readDraft, setDraftText } from './draft/draftStore';
import { CHAT_RECORD_VERSION } from './hosting/chatRecord';
import { chatHostOf, fakeSeam, type HeldDaemon, heldDaemon } from './hosting/hostTestKit';
import { installHostSeam } from './hostSeam';
import type { BridgeCommand } from './protocol';
import { forgetStartsAsked, mayAskStart } from './subSession/startLimits';
import { askedRequest } from './subSession/subSessionActions';
import { MAX_STARTS } from './subSession/subSessionModel';

const input = vi.hoisted(() => ({ typed: [] as string[] }));

vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  readTerminalTail: () => '',
  inputTerminal: (_tabId: string, data: string) => input.typed.push(data),
}));

const HOST = 'host-1';
const T0 = new Date('2026-11-21T10:00:00Z');
const SESSION = '0192e4c1-8f00-7000-8000-000000000001';
const READY = { type: 'ready', pluginDir: '/p', rendezvous: '/r.json', cli: '2.1.325' };
const HELLO = {
  type: 'hello',
  protocol: CHAT_PROTOCOL,
  cli: '2.1.325',
  model: 'claude-opus-5-5',
  effort: 'high',
  session: SESSION,
  plugin: '1.0.0',
  tier: 'user',
  managed: false,
  baseRef: null,
};
const event = (body: Record<string, unknown>) => ({ type: 'event', event: body });
const user = (text: string) => event({ kind: 'user', text, origin: '', images: 0 });
const turn = (id: string, words: string) => [
  event({ kind: 'turn_start', turn: id, session: SESSION }),
  event({ kind: 'text', turn: id, block: 'b', text: words }),
];
const turnEnd = (id: string) =>
  event({ kind: 'turn_end', turn: id, reason: 'answer', detail: '', durationMs: 1200 });
const START = {
  title: 'Docs',
  prompt: 'Write the docs',
  context: '',
  worktree: false,
  folder: null,
  isAsked: false,
};
const LAUNCH = { resume: null, fork: false, claim: null, mode: null, worktree: null };
const LAUNCHED = { ...LAUNCH, model: null, effort: 'xhigh' };

let daemon: HeldDaemon;
let side: ReturnType<typeof fakeSeam>;
let uninstall: () => void;

const chat = (tabId: string): ChatState => {
  const found = useChatStore.getState().chats[tabId];
  if (!found) throw new Error(`no chat for ${tabId}`);
  return found;
};
const typesWritten = () =>
  daemon.written(HOST).map((command) => (typeof command === 'string' ? 'program' : command.type));
const answersWritten = () =>
  daemon.written(HOST).filter((command): command is Extract<BridgeCommand, { type: 'answer' }> => {
    return typeof command === 'object' && command.type === 'answer';
  });

function openTab(): string {
  const tabId = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
  side.hosts.set(tabId, HOST);
  return tabId;
}

function startTab(tabId: string): Promise<string[]> {
  const args = startChatBridge(tabId, { client: daemon.client, instance: 'account' }, '/work');
  daemon.open(HOST);
  return args;
}

/** The app goes away without ending anything, and a new launch installs its seam. */
function quit(tabId: string): void {
  uninstall();
  forgetChat(tabId);
  daemon.clearWritten(HOST);
  vi.setSystemTime(T0);
  uninstall = installHostSeam(side.seam);
}

/** What a launch that never ran this tab finds: a record, and the bridge's log. */
function recorded(tabId: string, record: Record<string, unknown>, lines: readonly unknown[]): void {
  side.records.set(tabId, { v: CHAT_RECORD_VERSION, launch: LAUNCHED, ...record });
  for (const line of lines) daemon.say(HOST, line);
}

async function isSettled(promise: Promise<unknown>): Promise<boolean> {
  let isDone = false;
  void promise.then(() => {
    isDone = true;
  });
  await vi.advanceTimersByTimeAsync(0);
  return isDone;
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(T0);
  daemon = heldDaemon();
  side = fakeSeam(daemon.client);
  uninstall = installHostSeam(side.seam);
});

afterEach(() => {
  uninstall();
  for (const tabId of Object.keys(useChatStore.getState().chats)) forgetChat(tabId);
  useTerminalStore.getState().closeAll();
  input.typed.length = 0;
  vi.useRealTimers();
});

describe('a held bridge', () => {
  it('starts held in the tab’s host, with its program and init once open', () => {
    const tabId = openTab();
    void startTab(tabId);
    expect(daemon.started).toEqual([
      expect.objectContaining({ slot: { id: HOST, role: 'bridge' } }),
    ]);
    expect(daemon.plain).toEqual([]);
    expect(typesWritten()).toEqual(['program', 'init']);
  });

  it('is watched again from where it stopped when the daemon lets go of a lagging window', () => {
    const tabId = openTab();
    void startTab(tabId);
    daemon.say(HOST, READY);
    daemon.say(HOST, HELLO);
    daemon.lag(HOST);
    expect(daemon.attached).toEqual([{ host: HOST, role: 'bridge', after: 2 }]);
    daemon.say(HOST, user('hi'));
    daemon.replay(HOST);
    expect(chat(tabId).items).toMatchObject([{ kind: 'user', text: 'hi' }]);
  });

  it('lets go without ending anything when another window takes it over', () => {
    const tabId = openTab();
    void startTab(tabId);
    daemon.say(HOST, READY);
    daemon.say(HOST, HELLO);
    daemon.client.attachChatHost({ host: HOST, role: 'bridge' }, { onEvent() {}, onData() {} });
    expect(chat(tabId).phase).toBe('active');
    expect(daemon.closes(HOST)).toBe(0);
  });
});

describe('rejoining a held bridge', () => {
  it('rebuilds from the lines it had taken in what it had when it stayed, and asks nothing then', async () => {
    const tabId = openTab();
    void startTab(tabId);
    const lines = [
      READY,
      HELLO,
      user('first'),
      ...turn('t1', 'Hello there'),
      event({ kind: 'tool_start', id: 'c1', tool: 'Bash', input: { command: 'ls' }, agent: null }),
      {
        type: 'permission',
        id: '1',
        kind: 'permission',
        tool: 'Bash',
        input: {},
        canRemember: true,
      },
      { type: 'answered', id: '1', decision: 'allow', label: 'Allow once' },
      event({ kind: 'tool_end', id: 'c1', isError: false, text: 'a\nb', agent: null }),
      turnEnd('t1'),
    ];
    for (const line of lines) daemon.say(HOST, line);
    await vi.advanceTimersByTimeAsync(300);
    const { hasUnseenEnd: _left, ...stayed } = chat(tabId);
    quit(tabId);

    side.restore(tabId, chatHostOf(HOST));
    expect(typesWritten()).toEqual([]);
    daemon.replay(HOST);
    const { hasUnseenEnd, ...rebuilt } = chat(tabId);
    expect(rebuilt).toEqual(stayed);
    expect(rebuilt).toMatchObject({ phase: 'active', sessionId: SESSION, effort: 'xhigh' });
    expect(rebuilt.items).toMatchObject([
      { kind: 'user', text: 'first' },
      { kind: 'assistant', text: 'Hello there' },
      { kind: 'tool', state: 'done', output: 'a\nb' },
      { kind: 'request', state: 'allowed', summary: 'Allow once' },
      { kind: 'turn_summary', durationMs: 1200 },
    ]);
    // A turn that ended while the app was here was there to be seen.
    expect(hasUnseenEnd).toBe(false);
    const asked = typesWritten();
    expect(asked).not.toContain('program');
    expect(asked).not.toContain('init');
    expect(asked).not.toContain('read_session');
    expect(asked).not.toContain('answer');
    // Once live, what the view asks a session is asked again.
    expect(asked).toEqual(
      expect.arrayContaining([
        'usage',
        'list_commands',
        'list_models',
        'read_modes',
        'list_sessions',
        'read_title',
        'view',
      ]),
    );
  });

  it('takes what came while the app was away as live, and what it had seen only as state', async () => {
    const tabId = openTab();
    recorded(tabId, { seenSeq: 6 }, [
      READY,
      HELLO,
      { type: 'permission', id: '1', kind: 'sessions', tool: 'list', input: {} },
      { type: 'answered', id: '1', decision: 'allow' },
      // Taken in before, and never answered: asked again once live.
      { type: 'permission', id: '2', kind: 'sessions', tool: 'list', input: {} },
      user('first'),
      // Came while the app was away.
      ...turn('t1', 'Done'),
      { type: 'permission', id: '3', kind: 'sessions', tool: 'list', input: {} },
      turnEnd('t1'),
    ]);
    side.restore(tabId, chatHostOf(HOST));
    daemon.replay(HOST);
    await vi.advanceTimersByTimeAsync(0);
    expect(answersWritten().map((answer) => answer.id)).toEqual(['3', '2']);
    expect(chat(tabId)).toMatchObject({ isRunning: false, hasUnseenEnd: true });
    expect(chat(tabId).items.map((item) => item.kind)).toEqual([
      'user',
      'assistant',
      'turn_summary',
    ]);
  });

  it('puts an unanswered sub-session request back as a waiting card without checking it again', () => {
    const tabId = openTab();
    recorded(tabId, { seenSeq: 3 }, [
      READY,
      HELLO,
      { type: 'permission', id: '9', kind: 'session', tool: 'start', input: START },
    ]);
    // The account asked for as many starts as it may lately: checked again, it would be refused.
    while (mayAskStart(1, MAX_STARTS));
    try {
      side.restore(tabId, chatHostOf(HOST));
      daemon.replay(HOST);
      expect(chat(tabId).items).toMatchObject([
        { kind: 'request', id: 'request-9', state: 'pending' },
      ]);
      expect(askedRequest(tabId, 'request-9')).toMatchObject({ title: 'Docs' });
      expect(answersWritten()).toEqual([]);
    } finally {
      forgetStartsAsked();
    }
  });

  it('checks a sub-session request that came while the app was away, as it would have then', () => {
    const tabId = openTab();
    recorded(tabId, { seenSeq: 2 }, [
      READY,
      HELLO,
      { type: 'permission', id: '9', kind: 'session', tool: 'start', input: START },
    ]);
    while (mayAskStart(1, MAX_STARTS));
    try {
      side.restore(tabId, chatHostOf(HOST));
      daemon.replay(HOST);
      expect(answersWritten()).toMatchObject([{ id: '9', decision: 'deny' }]);
    } finally {
      forgetStartsAsked();
    }
  });

  it('never brings back a card the bridge said was answered', () => {
    const tabId = openTab();
    recorded(tabId, { seenSeq: 5 }, [
      READY,
      HELLO,
      {
        type: 'permission',
        id: '4',
        kind: 'permission',
        tool: 'Bash',
        input: {},
        canRemember: true,
      },
      { type: 'permission', id: '5', kind: 'session', tool: 'start', input: START },
      { type: 'answered', id: '4', decision: 'allow', label: 'Always allow Bash(ls)' },
      { type: 'answered', id: '5', decision: 'deny' },
    ]);
    side.restore(tabId, chatHostOf(HOST));
    daemon.replay(HOST);
    expect(chat(tabId).items).toMatchObject([
      { id: 'request-4', state: 'allowed', summary: 'Always allow Bash(ls)' },
      { id: 'request-5', state: 'denied' },
    ]);
    expect(askedRequest(tabId, 'request-5')).toBeNull();
  });

  it('only watches again a `ready` replayed while claude runs', async () => {
    const tabId = openTab();
    const first = startTab(tabId);
    daemon.say(HOST, READY);
    await expect(first).resolves.toContain('--plugin-dir');
    quit(tabId);
    daemon.say(HOST, HELLO);
    side.restore(tabId, chatHostOf(HOST));
    daemon.replay(HOST);
    const again = startChatBridge(tabId, { client: daemon.client, instance: 'account' }, '/work');
    expect(await isSettled(again)).toBe(false);
    expect(typesWritten()).not.toContain('program');
    expect(chat(tabId).phase).toBe('active');
  });

  it('starts claude from a `ready` that came while the app was away, when it never started', async () => {
    const tabId = openTab();
    recorded(tabId, { seenSeq: 0, launch: LAUNCH }, [READY]);
    side.restore(tabId, chatHostOf(HOST, { terminal: null }));
    daemon.replay(HOST);
    const args = startChatBridge(tabId, { client: daemon.client, instance: 'account' }, '/work');
    await expect(args).resolves.toEqual(expect.arrayContaining(['--plugin-dir', '/p']));
    expect(typesWritten()).not.toContain('init');
  });

  it('gives each request this launch’s mark, so no replayed answer settles it', async () => {
    const tabId = openTab();
    recorded(tabId, { seenSeq: 2 }, [READY, HELLO]);
    side.restore(tabId, chatHostOf(HOST));
    const filling = fillPrompt(tabId, 'next', 'replace');
    const sent = daemon.written(HOST).find((command) => command.type === 'fill_prompt');
    const requestId = sent && 'requestId' in sent ? sent.requestId : '';
    expect(requestId).toMatch(/^p-[0-9a-z]{6}-1$/);
    // An earlier launch's answers, under its own ids, come back in the replay.
    for (const old of ['p-1', 'p-abcdef-1']) {
      daemon.say(
        HOST,
        event({ kind: 'prompt_filled', requestId: old, isFilled: false, refusal: 'draft' }),
      );
    }
    daemon.replay(HOST);
    expect(await isSettled(filling)).toBe(false);
    daemon.say(HOST, event({ kind: 'prompt_filled', requestId, isFilled: true, refusal: null }));
    await expect(filling).resolves.toBe('filled');
  });

  it('sends what waited once the app is back and the turn has ended', async () => {
    const tabId = openTab();
    void startTab(tabId);
    for (const line of [READY, HELLO, user('first'), ...turn('t1', 'Working')])
      daemon.say(HOST, line);
    setDraftText(tabId, 'and then this');
    await expect(sendDraft(tabId)).resolves.toBe('queued');
    expect(side.patches.at(-1)).toMatchObject({
      isImmediate: true,
      value: { waiting: [{ text: 'and then this', state: 'waiting' }], draft: '' },
    });
    quit(tabId);
    daemon.say(HOST, turnEnd('t1'));
    useTerminalStore.getState().updateTab(tabId, { phase: 'ready' });
    side.restore(tabId, chatHostOf(HOST));
    expect(chat(tabId).waiting).toEqual([]);
    daemon.replay(HOST);
    await vi.advanceTimersByTimeAsync(0);
    await vi.dynamicImportSettled();
    expect(chat(tabId).waiting).toEqual([]);
    const fill = daemon.written(HOST).find((command) => command.type === 'fill_prompt');
    expect(fill).toMatchObject({ text: 'and then this ' });
  });

  it('loads the past as a resume does when the log was cut, and says what was not kept', () => {
    const tabId = openTab();
    recorded(tabId, { seenSeq: 9, cli: '2.1.325', session: SESSION }, [
      READY,
      HELLO,
      user('first'),
      ...turn('t1', 'one'),
      turnEnd('t1'),
      user('second'),
      ...turn('t2', 'two'),
    ]);
    daemon.cut(HOST, 4);
    side.restore(tabId, chatHostOf(HOST));
    daemon.replay(HOST);
    const read = daemon.written(HOST).find((command) => command.type === 'read_session');
    expect(read).toMatchObject({ id: SESSION });
    const requestId = read && 'requestId' in read ? read.requestId : '';
    daemon.say(HOST, {
      type: 'history_chunk',
      requestId,
      items: [
        { k: 'user', text: 'first', images: 0 },
        { k: 'text', text: 'one' },
        { k: 'user', text: 'second', images: 0 },
      ],
    });
    daemon.say(HOST, { type: 'history_end', requestId, chunks: 1, isPartial: false });
    const items = chat(tabId).items.map((item) =>
      item.kind === 'notice' ? item.code : `${item.kind}:${'text' in item ? item.text : ''}`,
    );
    expect(items).toEqual([
      'user:first',
      'assistant:one',
      'replay_truncated',
      'user:second',
      'assistant:two',
    ]);
    expect(chat(tabId)).toMatchObject({ phase: 'active', sessionId: SESSION, isRunning: true });
  });

  it('puts back what was written and what waited when the host ended, and says why on carrying on', async () => {
    const tabId = openTab();
    recorded(
      tabId,
      { draft: 'half a thought', waiting: [{ id: 'w1', text: 'queued words', images: [] }] },
      [],
    );
    side.restore(
      tabId,
      chatHostOf(HOST, { state: { kind: 'ended', endedBy: 'daemon_restarted' } }),
    );
    await vi.advanceTimersByTimeAsync(0);
    expect(daemon.attached).toEqual([]);
    expect(useChatStore.getState().chats[tabId]).toBeUndefined();
    void startChatBridge(tabId, { client: daemon.client, instance: 'account' }, '/work');
    expect(chat(tabId).items).toMatchObject([
      { kind: 'notice', code: 'host_ended', detail: 'daemon_restarted' },
    ]);
    expect(readDraft(tabId).text).toBe('queued words\n\nhalf a thought');
  });

  it('carries on a host another version of the app made instead of watching it', () => {
    const tabId = openTab();
    recorded(tabId, { seenSeq: 2 }, [READY, HELLO]);
    side.restore(tabId, chatHostOf(HOST, { appVersion: '0.9.0' }));
    expect(daemon.attached).toEqual([]);
    void startChatBridge(tabId, { client: daemon.client, instance: 'account' }, '/work');
    expect(chat(tabId).items).toMatchObject([{ kind: 'notice', code: 'host_ended' }]);
  });
});

describe('a tab with no host', () => {
  it('starts its bridge as an ordinary session and writes no record', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
    void startChatBridge(tabId, { client: daemon.client, instance: 'account' }, '/work');
    expect(daemon.started).toEqual([]);
    expect(daemon.plain).toHaveLength(1);
    setDraftText(tabId, 'typed');
    await vi.advanceTimersByTimeAsync(2000);
    expect(side.patches).toEqual([]);
  });

  it('starts as before when no seam is installed', () => {
    uninstall();
    const tabId = openTab();
    void startChatBridge(tabId, { client: daemon.client, instance: 'account' }, '/work');
    expect(daemon.started).toEqual([]);
    expect(daemon.plain).toHaveLength(1);
    uninstall = installHostSeam(side.seam);
  });
});
