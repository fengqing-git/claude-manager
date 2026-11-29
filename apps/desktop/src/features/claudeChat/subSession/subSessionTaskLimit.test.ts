// The account's limit of Claude's own work at once, played on the mock through the app's own
// flows: the sub-sessions Claude started that still run and the delegated tasks the account hands
// out or works on share one limit the person set, which also caps the sub-sessions open in a
// conversation and in the account and sets how fast starts may come; tabs the person opened never
// count, a lower limit closes nothing, and automatic leaves the old caps alone.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SUB_SESSION_WORDS } from '@/ipc/mock/scripts/chatSubSessions';
import type { TeamJob, TeamJobState } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { forgetChat } from '../bridgeSession';
import { accountTasksOf, noteAccountTasks, setAccountTasks } from './accountTasks';
import { askedRequest, startAsked, takeStartRequest } from './subSessionActions';
import { MAX_STARTS } from './subSessionModel';
import { useSubSessionStore } from './subSessionStore';
import {
  CWD,
  type PlayedTerminal,
  pass,
  playSubSessions,
  replies,
  SLOT,
  startCard,
  terminal,
} from './subSessionTestPlay';

const terminals = vi.hoisted(() => new Map<string, PlayedTerminal>());

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal(tabId: string) {
    forgetChat(tabId);
    const entry = terminals.get(tabId);
    terminals.delete(tabId);
    entry?.close();
  },
  readTerminalTail: (tabId: string, rows: number) =>
    (terminals.get(tabId)?.output ?? '').split('\n').slice(-rows).join('\n'),
  inputTerminal: (tabId: string, data: string) => terminals.get(tabId)?.write(data),
}));

const play = playSubSessions(terminals);
const { openParent, say } = play;

const AT = '2026-11-17T09:00:00Z';
const CARDED = { title: 'Split', prompt: 'Split it off.', worktree: false, folder: null };
const work = sampleInstance('work');

function job(id: string, state: TeamJobState, leader: string, helper: string): TeamJob {
  return {
    id,
    leader,
    number: 1,
    priority: 'normal',
    rank: 0,
    folder: '/Users/me/app',
    helper,
    helperName: 'Helper',
    title: id,
    state,
    branch: `cm/helper/${id}`,
    worktree: `${CWD}/.claude/worktrees/cm-helper-${id}`,
    createdAt: AT,
    updatedAt: AT,
  };
}

/** The lists as the daemon would give them, with Work's limit set (or automatic). */
function limitWork(taskLimit: number | null, jobs: TeamJob[] = []): void {
  const { taskLimit: _automatic, ...instance } = work.instance;
  noteAccountTasks(
    [
      { ...work, instance: taskLimit === null ? instance : { ...instance, taskLimit } },
      sampleInstance('personal'),
    ],
    jobs,
  );
}

const childrenOf = (tabId: string) =>
  Object.values(terminal().tabs).filter((tab) => tab.parent === tabId);
const refusalOf = (tabId: string) =>
  useSubSessionStore.getState().records[`${tabId}/${startCard(tabId)?.id ?? ''}`]?.refusal ?? null;
const recordedRefusal = (tabId: string, itemId: string) =>
  useSubSessionStore.getState().records[`${tabId}/${itemId}`]?.refusal ?? null;

/** Sub-sessions of other conversations in the account, ended: with a number set, they hold no place. */
function endedElsewhere(count: number): void {
  const other = terminal().openTab(SLOT, 'claude', CWD);
  for (let index = 0; index < count; index += 1) {
    const tab = terminal().openTab(SLOT, 'claude', CWD, { parent: other, isBackground: true });
    terminal().updateTab(tab, { phase: 'exited', exitCode: 0 });
  }
}

/** Claude asks for `count` starts that wait for a card; true while each was let through. */
function askCarded(parent: string, from: number, count: number): boolean {
  let isAllLet = true;
  for (let index = from; index < from + count; index += 1) {
    takeStartRequest(parent, `r${index}`, { ...CARDED, isAsked: false });
    isAllLet &&= askedRequest(parent, `request-r${index}`) !== null;
  }
  return isAllLet;
}

/** The person asks the conversation for a sub-session, and its turn ends. */
async function ask(parent: string): Promise<void> {
  await say(parent, SUB_SESSION_WORDS.asked);
  await pass(4000);
}

beforeEach(() => play.setUp());
afterEach(async () => {
  await play.tearDown();
  setAccountTasks(SLOT, null);
});

describe('a limit the person set', () => {
  it('refuses the start past it, telling Claude the numbers', async () => {
    limitWork(2, [job('lead', 'working', ids.work, ids.personal)]);
    const parent = await openParent();
    await ask(parent);
    expect(childrenOf(parent)).toHaveLength(1);

    await ask(parent);
    expect(startCard(parent)?.state).toBe('denied');
    expect(refusalOf(parent)).toBe('busy');
    expect(childrenOf(parent)).toHaveLength(1);
    expect(replies(parent)).toContain(
      "This account runs at most 2 of Claude's own sub-sessions and delegated tasks at once, " +
        'as the person set it, and 2 are running now.',
    );
  });

  it('caps a conversation’s sub-sessions at it, naming the number', async () => {
    limitWork(2);
    const parent = await openParent();
    await ask(parent);
    await ask(parent);
    expect(childrenOf(parent)).toHaveLength(2);

    await ask(parent);
    expect(startCard(parent)?.state).toBe('denied');
    expect(refusalOf(parent)).toBe('limit');
    expect(childrenOf(parent)).toHaveLength(2);
    expect(replies(parent)).toContain(
      'This conversation already has 2 sub-sessions running and may have at most 2 at once, as ' +
        'the person set it; wait for one to end, or the person can close some.',
    );
  });

  it('counts only sub-sessions that have not ended, in the account and in a conversation', async () => {
    limitWork(3);
    const parent = await openParent();
    endedElsewhere(3);
    await ask(parent);
    await ask(parent);
    expect(childrenOf(parent)).toHaveLength(2);
    for (const child of childrenOf(parent)) {
      terminal().updateTab(child.id, { phase: 'exited', exitCode: 0 });
    }
    // Five ended tabs stay open, two of them this conversation's: none holds a place.
    await ask(parent);
    await ask(parent);
    await ask(parent);
    expect(startCard(parent)?.state).toBe('allowed');
    expect(childrenOf(parent)).toHaveLength(5);

    await ask(parent);
    expect(refusalOf(parent)).toBe('limit');
    expect(replies(parent)).toContain(
      'This conversation already has 3 sub-sessions running and may have at most 3 at once',
    );
  });

  it('lets as many starts be asked for in a while as it allows, when that is more than 8', async () => {
    limitWork(20);
    const parent = await openParent();
    expect(askCarded(parent, 0, 20)).toBe(true);
    await say(parent, SUB_SESSION_WORDS.card);
    expect(startCard(parent)?.state).toBe('denied');
    expect(refusalOf(parent)).toBe('rate');
    expect(replies(parent)).toContain('at most 20 may be asked for in 10 minutes');
  });

  it('keeps 8 starts in a while when it is lower', async () => {
    limitWork(4);
    const parent = await openParent();
    expect(askCarded(parent, 0, MAX_STARTS)).toBe(true);
    takeStartRequest(parent, 'flood', { ...CARDED, isAsked: false });
    expect(recordedRefusal(parent, 'request-flood')).toBe('rate');
  });

  it('counts the delegated tasks running as leader and as helper, not paused or ended ones', async () => {
    limitWork(3, [
      job('lead', 'working', ids.work, ids.personal),
      job('help', 'pausing', ids.clientA, ids.work),
      job('soon', 'starting', ids.personal, ids.research),
      job('rest', 'paused', ids.work, ids.research),
      job('done', 'done', ids.clientA, ids.work),
      job('gone', 'cancelled', ids.work, ids.personal),
    ]);
    expect(accountTasksOf(SLOT)).toEqual({ limit: 3, delegated: 2 });
    const parent = await openParent();
    await ask(parent);
    expect(childrenOf(parent)).toHaveLength(1);

    await ask(parent);
    expect(refusalOf(parent)).toBe('busy');
    expect(replies(parent)).toContain('at most 3 of');
    expect(replies(parent)).toContain('and 3 are running now');
  });

  it('frees a place in what runs when a sub-session ends, though its tab stays open', async () => {
    limitWork(2, [job('lead', 'working', ids.work, ids.personal)]);
    const parent = await openParent();
    await ask(parent);
    const [first] = childrenOf(parent);
    if (!first) throw new Error('no sub-session opened');
    await ask(parent);
    expect(refusalOf(parent)).toBe('busy');
    expect(replies(parent)).toContain('and 2 are running now');

    terminal().updateTab(first.id, { phase: 'exited', exitCode: 0 });
    await ask(parent);
    expect(startCard(parent)?.state).toBe('allowed');
    expect(childrenOf(parent)).toHaveLength(2);

    // Its tab stays open but holds no place: the running one and the task fill the 2.
    await ask(parent);
    expect(refusalOf(parent)).toBe('busy');
    expect(childrenOf(parent)).toHaveLength(2);
  });

  it('closes nothing when lowered below what runs, and refuses the next start', async () => {
    limitWork(3);
    const parent = await openParent();
    await ask(parent);
    await ask(parent);
    const running = childrenOf(parent).map((tab) => [tab.id, tab.phase]);
    expect(running).toHaveLength(2);

    limitWork(1);
    await pass(1000);
    expect(childrenOf(parent).map((tab) => [tab.id, tab.phase])).toEqual(running);
    await ask(parent);
    expect(refusalOf(parent)).toBe('limit');
    expect(replies(parent)).toContain(
      'This conversation already has 2 sub-sessions running and may have at most 1 at once, as ' +
        'the person set it',
    );
    expect(childrenOf(parent).map((tab) => [tab.id, tab.phase])).toEqual(running);
  });

  it('is checked again when the person presses Start', async () => {
    limitWork(null);
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.card);
    const card = startCard(parent);
    expect(card?.state).toBe('pending');

    limitWork(1, [job('lead', 'working', ids.work, ids.personal)]);
    startAsked(parent, card?.id ?? '');
    expect(startCard(parent)?.state).toBe('denied');
    expect(refusalOf(parent)).toBe('busy');
    expect(childrenOf(parent)).toHaveLength(0);
  });

  it('never counts a tab the person opened', async () => {
    limitWork(1);
    const parent = await openParent();
    terminal().openTab(SLOT, 'claude', CWD, { chat: true });
    terminal().openTab(SLOT, 'shell', CWD);
    await ask(parent);
    expect(startCard(parent)?.state).toBe('allowed');
    expect(childrenOf(parent)).toHaveLength(1);
  });
});

describe('automatic', () => {
  it('leaves starts to the old caps, whatever delegated tasks run', async () => {
    limitWork(
      null,
      ['a', 'b', 'c', 'd'].map((id) => job(id, 'working', ids.work, ids.personal)),
    );
    expect(accountTasksOf(SLOT)).toEqual({ limit: null, delegated: 4 });
    const parent = await openParent();
    await ask(parent);
    await ask(parent);
    expect(childrenOf(parent)).toHaveLength(2);
  });

  it('keeps 8 starts in a while', async () => {
    limitWork(null);
    const parent = await openParent();
    expect(askCarded(parent, 0, MAX_STARTS)).toBe(true);
    await say(parent, SUB_SESSION_WORDS.card);
    expect(refusalOf(parent)).toBe('rate');
    expect(replies(parent)).toContain('at most 8 may be asked for in 10 minutes');
  });

  it('keeps the account’s 12 sub-sessions, ended ones included', async () => {
    limitWork(null);
    const parent = await openParent();
    endedElsewhere(11);
    await ask(parent);
    expect(startCard(parent)?.state).toBe('allowed');
    await ask(parent);
    expect(refusalOf(parent)).toBe('account');
    expect(replies(parent)).toContain(
      'This account already has 12 sub-sessions open, ended ones included, and may have at most ' +
        '12; the person can close some.',
    );
  });

  it('is what an account not read yet gets', () => {
    setAccountTasks(SLOT, null);
    expect(accountTasksOf(SLOT)).toEqual({ limit: null, delegated: 0 });
    noteAccountTasks([sampleInstance('personal')], undefined);
    expect(accountTasksOf(SLOT)).toEqual({ limit: null, delegated: 0 });
  });
});
