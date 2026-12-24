import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { DaemonError } from '@/ipc/errors';
import { answerRequest, stopTurn } from '../chatActions';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { holdOwnSession } from '../ownSession';
import { switchFast } from '../sessionModes';
import { stopTask } from '../tasks/taskStop';
import { clearFinishedTasks } from '../tasks/tasksActions';
import { DESKTOP_CAPABILITIES, SKIP_QUESTIONS } from './chatContract';
import { canSkipQuestions } from './daemonCommands';
import { reconnectMcp } from './daemonControls';
import { linkOf } from './daemonLink';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, HELLO, settle } from './daemonTestKit';
import { chatRef, DaemonLog, INSTANCE, iso, START_MS } from './fixtures/daemonLog';
import { DESKTOP } from './fixtures/desktopFrame';
import { userBody } from './fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const ORIGIN = '99999999-2222-4333-8444-555555555555';
const STAND_IN = chatRef('aaaaaaaa-2222-4333-8444-555555555555');
const OWN = chatRef('bbbbbbbb-2222-4333-8444-555555555555');

let tabId = '';
let fake: FakeChatClient;

const chat = () => useChatStore.getState().chats[tabId];
const tab = () => useTerminalStore.getState().tabs[tabId];
const sentChats = () =>
  (fake.sent('chat.command') as { chat: { session: string } }[]).map((call) => call.chat.session);

beforeEach(async () => {
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: STAND_IN, host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.desktopCommand', () => null)
    .answer('chat.command', () => ({ outcome: 'done' }));
  tabId = useTerminalStore
    .getState()
    .openTab(4, 'claude', '/work', { chat: true, resume: ORIGIN, fork: true });
  const launch = { resume: ORIGIN, fork: true };
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), launch);
});

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
});

describe('a fork on the daemon’s engine', () => {
  it('goes by its stand-in until it is named, then by its own session, never holding the stand-in', async () => {
    expect(linkOf(tabId)).toMatchObject({ chat: STAND_IN, standIn: STAND_IN });
    const before = new DaemonLog(STAND_IN);
    before.add('user-1', userBody('carry on'));
    fake.watch.watching('main:tab').push('opened', before.opened());
    holdOwnSession(tabId);
    expect(tab()).toMatchObject({ resume: ORIGIN, fork: true });

    fake.watch.push('followed', { previous: STAND_IN, chat: OWN });
    const named = new DaemonLog(OWN);
    named.add('user-1', userBody('carry on'));
    fake.watch.push('opened', named.opened());
    expect(linkOf(tabId)).toMatchObject({ chat: OWN, standIn: null });
    expect(chat()?.sessionId).toBe(OWN.session);
    holdOwnSession(tabId);
    // Taken up later, the tab resumes the fork's own session, never forks again.
    expect(tab()?.resume).toBe(OWN.session);
    expect(tab()?.fork).toBeUndefined();

    stopTurn(tabId);
    await settle();
    expect(sentChats()).toEqual([OWN.session]);
  });

  it('sends a command again, to its own session, that reached the stand-in once it was named', async () => {
    fake.watch.watching('main:tab').push('opened', new DaemonLog(STAND_IN).opened());
    fake.answer('chat.command', (params) => {
      if ((params as { chat: { session: string } }).chat.session === OWN.session) {
        return { outcome: 'done' };
      }
      // Named while the command was on its way: the daemon says it names another chat.
      fake.watch.push('followed', { previous: STAND_IN, chat: OWN });
      throw new DaemonError({
        code: 'invalid_request',
        message: 'the command names another chat',
        params: { reason: 'otherChat' },
      });
    });
    stopTurn(tabId);
    await settle(12);
    const sent = fake.sent('chat.command') as { chat: { session: string }; key: string }[];
    expect(sent.map((call) => call.chat.session)).toEqual([STAND_IN.session, OWN.session]);
    expect(sent[1]?.key).toBe(sent[0]?.key);
  });
});

describe('the desktop’s own commands', () => {
  beforeEach(() => {
    fake.watch.watching('main:tab').push('opened', new DaemonLog(STAND_IN).opened());
  });

  const keyOf = (index: number) =>
    (fake.sent('chat.desktopCommand') as { key: string }[])[index]?.key ?? '';

  it('say what the CLI made of them, its reason too, by their keys', async () => {
    const asked = switchFast(tabId, true);
    await settle();
    fake.watch.push('desktop', {
      ...DESKTOP,
      chat: STAND_IN,
      outcomes: [
        { key: keyOf(0), action: 'setFast', result: 'failed', reason: 'Fast mode needs credits.' },
      ],
    });
    expect(await asked).toEqual({ status: 'failed', refusal: 'Fast mode needs credits.' });
  });

  it('bring a task cleared from the panel back, for good, once it runs again', () => {
    const tell = (state: string) => {
      const task = { id: 'a1', kind: 'agent', title: 'Look around', state, isBackground: true };
      fake.watch.push('desktop', { ...DESKTOP, chat: STAND_IN, tasks: [task] });
    };
    const isCleared = () => chat()?.tasks[0]?.isCleared;
    tell('done');
    clearFinishedTasks(tabId);
    tell('done');
    expect(isCleared()).toBe(true);
    // Asked to go on, a subagent keeps its id.
    tell('running');
    expect(isCleared()).toBe(false);
    tell('done');
    expect(isCleared()).toBe(false);
  });

  it('stop a task by its id in the panel, and say why not when the CLI would not', async () => {
    fake.watch.push('desktop', {
      ...DESKTOP,
      chat: STAND_IN,
      tasks: [
        {
          id: 'b1',
          kind: 'shell',
          title: 'Dev server',
          detail: '',
          command: 'npm run dev',
          state: 'running',
          isBackground: true,
          cliId: 'bash_7',
          steps: [],
          stepCount: 0,
          summary: '',
          result: '',
          isHandedBack: false,
        },
      ],
    });
    const asked = stopTask(tabId, 'b1');
    await settle();
    expect(fake.sent('chat.desktopCommand')[0]).toMatchObject({
      action: { kind: 'stopTask', task: 'b1' },
    });
    fake.watch.push('desktop', {
      ...DESKTOP,
      chat: STAND_IN,
      outcomes: [{ key: keyOf(0), action: 'stopTask', result: 'failed', reason: 'Not yours.' }],
    });
    expect(await asked).toEqual({ status: 'failed', reason: 'Not yours.' });
  });

  it('reconnect an MCP server, under way until the CLI answered, and fail when it ran nothing', async () => {
    const isOver = vi.fn();
    const asked = reconnectMcp(tabId, 'docs');
    void asked.then(isOver, isOver);
    await settle(12);
    expect(fake.sent('chat.desktopCommand')).toHaveLength(1);
    expect(isOver).not.toHaveBeenCalled();
    fake.watch.push('desktop', {
      ...DESKTOP,
      chat: STAND_IN,
      outcomes: [{ key: keyOf(0), action: 'reconnectMcp', result: 'done' }],
    });
    expect(await asked).toBeNull();
    const again = reconnectMcp(tabId, 'docs');
    const refused = expect(again).rejects.toThrow();
    await settle(12);
    fake.watch.push('desktop', {
      ...DESKTOP,
      chat: STAND_IN,
      outcomes: [{ key: keyOf(1), action: 'reconnectMcp', result: 'failed' }],
    });
    await refused;
  });

  /** Has the conversation's turns begin and end. */
  const turns = () => {
    const log = new DaemonLog(STAND_IN);
    fake.watch.push('opened', log.opened());
    return (state: 'replying' | 'idle') => {
      log.setStatus(
        state === 'replying' ? { state, turnStartedAt: iso(START_MS) } : { state },
        state === 'replying' ? [] : ['turnStartedAt'],
      );
      fake.watch.push('events', log.batch());
    };
  };
  const says = (index: number, result: 'unconfirmed' | 'done' | 'failed') =>
    fake.watch.push('desktop', {
      ...DESKTOP,
      chat: STAND_IN,
      outcomes: [{ key: keyOf(index), action: 'reconnectMcp', result }],
    });

  it.each(['done', 'failed'] as const)(
    'hear how a reconnect went (%s) that the CLI was still at when the daemon’s wait ended',
    async (result) => {
      const status = turns();
      status('replying');
      const isOver = vi.fn();
      const asked = reconnectMcp(tabId, 'docs').then(
        () => 'done',
        () => 'failed',
      );
      void asked.then(isOver);
      await settle(12);
      // The turn is over just in time for the CLI to begin, not to be done.
      status('idle');
      says(0, 'unconfirmed');
      await settle(12);
      expect(isOver).not.toHaveBeenCalled();
      says(0, result);
      expect(await asked).toBe(result);
    },
  );

  it.each<[string, number, () => void]>([
    ['as soon as the daemon stops waiting', 60_000, () => says(0, 'unconfirmed')],
    ['after one wait where the daemon says nothing either', 75_000, () => {}],
  ])(
    'take a reconnect the CLI says nothing of, with no turn to hold it back, for failed %s',
    async (_, wait, stop) => {
      turns()('idle');
      vi.useFakeTimers();
      try {
        const hasFailed = vi.fn();
        reconnectMcp(tabId, 'docs').catch(hasFailed);
        await vi.advanceTimersByTimeAsync(wait - 1);
        expect(hasFailed).not.toHaveBeenCalled();
        stop();
        await vi.advanceTimersByTimeAsync(1);
        expect(hasFailed).toHaveBeenCalledTimes(1);
      } finally {
        vi.useRealTimers();
      }
    },
  );

  it.each<[string, (log: DaemonLog) => void]>([
    [
      'a turn that began after it, and is over,',
      (log) => {
        log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
        fake.watch.push('events', log.batch());
        log.setStatus({ state: 'idle' }, ['turnStartedAt']);
        fake.watch.push('events', log.batch());
      },
    ],
    [
      'a turn the window was not told of while the connection was away',
      (log) => {
        log.add('summary-1', { kind: 'turnEnd', reason: 'done', files: [] });
        fake.watch.push('opened', log.opened());
      },
    ],
    [
      'a compaction',
      (log) => {
        log.setStatus({ state: 'replying' });
        fake.watch.push('events', log.batch());
        log.setStatus({ state: 'idle' });
        fake.watch.push('events', log.batch());
      },
    ],
  ])('hear how a reconnect went that %s held back', async (_, work) => {
    const log = new DaemonLog(STAND_IN);
    fake.watch.push('opened', log.opened());
    const isOver = vi.fn();
    const asked = reconnectMcp(tabId, 'docs').then(
      () => 'done',
      () => 'failed',
    );
    void asked.then(isOver);
    await settle(12);
    work(log);
    says(0, 'unconfirmed');
    await settle(12);
    expect(isOver).not.toHaveBeenCalled();
    says(0, 'done');
    expect(await asked).toBe('done');
  });

  it('hear how a reconnect went that a turn longer than the daemon’s wait held back', async () => {
    const status = turns();
    for (const [index, result] of (['failed', 'done'] as const).entries()) {
      status('replying');
      expect(chat()?.isRunning).toBe(true);
      const isOver = vi.fn();
      const asked = reconnectMcp(tabId, 'docs').then(
        () => 'done',
        () => 'failed',
      );
      void asked.then(isOver);
      await settle(12);
      says(index, 'unconfirmed');
      await settle(12);
      // The CLI reconnects only now.
      status('idle');
      await settle(12);
      expect(isOver, result).not.toHaveBeenCalled();
      says(index, result);
      expect(await asked).toBe(result);
    }
  });

  it('ask for skipping question cards, which the daemon then lets the tab do', async () => {
    expect(DESKTOP_CAPABILITIES).toContain(SKIP_QUESTIONS);
    expect(canSkipQuestions(tabId)).toBe(false);
    const other = useTerminalStore.getState().openTab(4, 'claude', '/work', { chat: true });
    try {
      const hello = { ...HELLO, capabilities: [...HELLO.capabilities, SKIP_QUESTIONS] };
      const skipping = new FakeChatClient()
        .answer('chat.start', () => ({ chat: OWN, host: 'h2' }))
        .answer('chat.ask', () => ({ replies: [] }))
        .answer('chat.command', () => ({ outcome: 'done' }));
      skipping.answer('chat.hello', () => hello);
      await startDaemonTab(other, skipping as never, freshHost('h2', INSTANCE), {});
      const log = new DaemonLog(OWN);
      log.add('request-q1', {
        kind: 'card',
        ask: {
          kind: 'question',
          questions: [
            { text: 'Which?', options: [{ label: 'A' }, { label: 'B' }], isMulti: false },
          ],
        },
        state: { state: 'pending' },
      });
      skipping.watch.watching('main:tab').push('opened', log.opened());
      expect(canSkipQuestions(other)).toBe(true);
      answerRequest(other, 'request-q1', 'deny');
      await settle();
      expect(skipping.sent('chat.command')[0]).toMatchObject({
        action: {
          kind: 'answer',
          card: 'request-q1',
          answer: { kind: 'question', answers: [], isSkipped: true },
        },
      });
    } finally {
      forgetChat(other);
      releaseChatHost(other);
      useTerminalStore.getState().closeTab(other);
    }
  });
});
