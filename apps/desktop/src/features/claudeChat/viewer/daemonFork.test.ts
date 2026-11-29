import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { DaemonError } from '@/ipc/errors';
import { answerRequest, forgetChat, stopTurn } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { holdOwnSession } from '../ownSession';
import { switchFast } from '../sessionModes';
import { stopTask } from '../tasks/taskStop';
import { canSkipQuestions } from './daemonCommands';
import { linkOf } from './daemonLink';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, HELLO_ON, settle } from './daemonTestKit';
import { DESKTOP_CAPABILITIES, engineSwitchOf, SKIP_QUESTIONS } from './engineSwitch';
import { chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';
import { userBody } from './fixtures/messages';
import { DESKTOP } from './fixtures/parity';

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
  const engine = engineSwitchOf(HELLO_ON as never);
  const launch = { resume: ORIGIN, fork: true };
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), launch, engine);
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

  it('stop a task, and say why not when the CLI would not', async () => {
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
      action: { kind: 'stopTask', task: 'bash_7' },
    });
    fake.watch.push('desktop', {
      ...DESKTOP,
      chat: STAND_IN,
      outcomes: [{ key: keyOf(0), action: 'stopTask', result: 'failed', reason: 'Not yours.' }],
    });
    expect(await asked).toEqual({ status: 'failed', reason: 'Not yours.' });
  });

  it('ask for skipping question cards, which the daemon then lets the tab do', async () => {
    expect(DESKTOP_CAPABILITIES).toContain(SKIP_QUESTIONS);
    expect(canSkipQuestions(tabId)).toBe(false);
    const other = useTerminalStore.getState().openTab(4, 'claude', '/work', { chat: true });
    try {
      const hello = { ...HELLO_ON, capabilities: [...HELLO_ON.capabilities, SKIP_QUESTIONS] };
      const skipping = new FakeChatClient()
        .answer('chat.start', () => ({ chat: OWN, host: 'h2' }))
        .answer('chat.ask', () => ({ replies: [] }))
        .answer('chat.command', () => ({ outcome: 'done' }));
      await startDaemonTab(
        other,
        skipping as never,
        freshHost('h2', INSTANCE),
        {},
        engineSwitchOf(hello as never),
      );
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
