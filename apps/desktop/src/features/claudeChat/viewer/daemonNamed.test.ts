// A conversation that its agent names while the tab shows it, as every new one with Codex and with
// Antigravity, and a fork with Claude: the log goes on as it was, under another name. Nothing the
// person wrote around that moment is lost or sent twice, whatever becomes of the watch meanwhile.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatRef, Provider, QueuedMessage } from '@/gen/proto';
import { readDraft, setDraftText } from '../draft/draftStore';
import { type AgentTab, closeAgentTabs, openAgentTab } from './agentTabKit';
import { linkOf } from './daemonLink';
import { sendDraft } from './daemonSend';
import { settle } from './daemonTestKit';
import { hasEngineFailed } from './engineFailure';
import { chatRef } from './fixtures/daemonLog';
import { assistantBody, userBody } from './fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
}));

const STAND_IN = chatRef();
const NAMED = chatRef('bbbbbbbb-2222-4333-8444-555555555555');
const RENAMED = chatRef('cccccccc-2222-4333-8444-555555555555');
const ORIGIN = '99999999-2222-4333-8444-555555555555';
const REOPEN_MS = 2000;
/** `MAX_RETRIES` of `daemonWatch.ts`. */
const MAX_RETRIES = 5;
const WORDS = 'fix the login';

let tab: AgentTab;

/** One nothing was said in yet, which goes by a stand-in. */
async function open(provider: Provider) {
  tab = await openAgentTab(provider, provider === 'claude' ? { resume: ORIGIN, fork: true } : {});
  expect(linkOf(tab.id)?.standIn).toEqual(STAND_IN);
}

/** The watch opens as the daemon has it: what came since, in the same log, and else all of it. */
function watchOpens() {
  const { log, fake } = tab;
  const { epoch, after } = fake.watch.params;
  const events = log.pending();
  const isSame = epoch === log.epoch && after != null;
  const said = isSame
    ? { kind: 'events' as const, events: [...events], next: log.next, hasLater: false }
    : log.opened();
  if (isSame) log.batch();
  fake.watch.watching('main:tab').push('opened', said);
}

/** The agent names it, and the watch says so, then shows it whole. */
function isNamed(chat: ChatRef = NAMED) {
  tab.log.chat = chat;
  tab.fake.watch.push('followed', { chat });
}
const says = (change: () => void) => {
  change();
  tab.fake.watch.push('events', tab.log.batch());
};
const answers = () => {
  tab.log.add('user-1', userBody(WORDS));
  tab.log.add('assistant-1', assistantBody('Done.'));
};
const queued: QueuedMessage = { id: 'q1', key: 'k', text: WORDS, images: [], isFailed: false };

const shown = () => tab.chat().items.flatMap((item) => ('text' in item ? item.text : []));
const sends = () => tab.fake.sent('chat.command') as { chat: ChatRef; key: string }[];

/** Presses Send on `WORDS`; the daemon answers once told to. */
function send(outcome: 'sent' | 'queued') {
  let answer = () => {};
  const isTold = new Promise<void>((resolve) => {
    answer = resolve;
  });
  tab.fake.answer('chat.command', async () => {
    await isTold;
    return outcome === 'queued' ? { outcome, position: 1 } : { outcome: 'done' };
  });
  setDraftText(tab.id, WORDS);
  const gone = sendDraft(tab.id, false);
  return async () => {
    answer();
    return gone;
  };
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
});
afterEach(() => {
  vi.useRealTimers();
  closeAgentTabs();
  useTerminalStore.getState().closeAll();
});

describe.each(['claude', 'codex', 'antigravity'] as const)('a conversation %s names', (who) => {
  beforeEach(() => open(who));

  it('keeps what was typed before that', () => {
    setDraftText(tab.id, 'half written');
    isNamed();
    watchOpens();
    expect(linkOf(tab.id)).toMatchObject({ chat: NAMED, standIn: null });
    expect(readDraft(tab.id).text).toBe('half written');
  });

  it('shows once what was on its way then, answered only later', async () => {
    const answer = send('sent');
    isNamed();
    watchOpens();
    expect(await answer()).toBe('sent');
    says(answers);
    expect(shown()).toEqual([WORDS, 'Done.']);
    expect(sends()).toHaveLength(1);
    expect(readDraft(tab.id).text).toBe('');
  });

  it('shows once what came with the snapshot, before the daemon answered', async () => {
    const answer = send('sent');
    tab.log.add('user-1', userBody(WORDS));
    isNamed();
    watchOpens();
    expect(shown()).toEqual([WORDS]);
    expect(await answer()).toBe('sent');
    expect(shown()).toEqual([WORDS]);
    expect(sends()).toHaveLength(1);
    expect(readDraft(tab.id).text).toBe('');
  });

  it('shows once what was answered and not drawn yet: waiting, then said', async () => {
    expect(await send('queued')()).toBe('queued');
    tab.log.setQueue([queued]);
    isNamed();
    watchOpens();
    expect(tab.chat().waiting.map(({ text }) => text)).toEqual([WORDS]);
    expect(shown()).toEqual([]);
    says(() => {
      tab.log.setQueue([]);
      answers();
    });
    expect(tab.chat().waiting).toEqual([]);
    expect(shown()).toEqual([WORDS, 'Done.']);
    expect(sends()).toHaveLength(1);
  });

  // The connection dropped, or the window fell behind.
  it.each(['disconnected', 'busy'] as const)(
    'goes on when the watch ends before the snapshot came (%s)',
    async (code) => {
      expect(await send('sent')()).toBe('sent');
      isNamed();
      tab.fake.watch.end({ code, message: 'gone' });
      vi.advanceTimersByTime(REOPEN_MS);
      expect(tab.fake.watch.params.chat).toEqual(NAMED);
      watchOpens();
      says(answers);
      expect(shown()).toEqual([WORDS, 'Done.']);
      expect(tab.chat().sessionId).toBe(NAMED.session);
    },
  );

  it('goes on when it was named while nobody watched', async () => {
    expect(await send('sent')()).toBe('sent');
    tab.fake.connect('reconnecting');
    tab.fake.watch.end({ code: 'disconnected', message: 'gone' });
    tab.log.chat = NAMED;
    tab.fake.connect('connected');
    watchOpens();
    // Before another word of it, so that what is sent next goes to it by its name.
    expect(linkOf(tab.id)).toMatchObject({ chat: NAMED, standIn: null });
    says(answers);
    expect(shown()).toEqual([WORDS, 'Done.']);
  });

  it('gives up on a snapshot that never comes, as on any watch', () => {
    isNamed();
    const before = tab.fake.watches.length;
    for (let round = 0; round < 3 * MAX_RETRIES; round += 1) {
      tab.fake.watch.end({ code: 'busy', message: 'behind' });
      vi.advanceTimersByTime(REOPEN_MS);
    }
    expect(tab.fake.watches.length - before).toBe(MAX_RETRIES);
    expect(hasEngineFailed(tab.id)).toBe(true);
  });

  it('asks no more than once for each name it gets meanwhile', () => {
    isNamed();
    tab.fake.watch.end({ code: 'busy', message: 'behind' });
    vi.advanceTimersByTime(REOPEN_MS);
    const before = tab.fake.watches.length;
    // Named again before that snapshot: it comes as the new one, or as that which is followed by it.
    tab.log.chat = RENAMED;
    watchOpens();
    says(answers);
    expect(tab.fake.watches).toHaveLength(before);
    expect(linkOf(tab.id)?.chat).toEqual(RENAMED);
    expect(shown()).toEqual([WORDS, 'Done.']);
  });

  it('takes only what it missed when the watch ends later, however long it is', () => {
    isNamed();
    watchOpens();
    says(answers);
    const held = tab.log.next - 1;
    tab.fake.watch.end({ code: 'busy', message: 'behind' });
    vi.advanceTimersByTime(REOPEN_MS);
    expect(tab.fake.watch.params).toMatchObject({ chat: NAMED, epoch: tab.log.epoch, after: held });
  });

  it('goes on when it was named again while nobody watched', async () => {
    isNamed();
    watchOpens();
    expect(await send('sent')()).toBe('sent');
    tab.fake.connect('reconnecting');
    tab.fake.watch.end({ code: 'disconnected', message: 'gone' });
    tab.log.chat = RENAMED;
    tab.fake.connect('connected');
    watchOpens();
    says(answers);
    watchOpens();
    await settle();
    expect(linkOf(tab.id)?.chat).toEqual(RENAMED);
    expect(shown()).toEqual([WORDS, 'Done.']);
    says(() => tab.log.add('user-2', userBody('and the tests')));
    expect(shown()).toEqual([WORDS, 'Done.', 'and the tests']);
  });
});
