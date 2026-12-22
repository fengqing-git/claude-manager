import { describe, expect, it } from 'vitest';
import notes from '@/features/claudeChat/crew/mergeNotes.json';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import type { DeskNotice, DeskNoticeAnswer, DeskNoticeBody } from '@/ipc/types';
import type { Reply } from '../model/entry';
import { FakeShell } from '../testing/fakeShell';
import { approval, chat, noticeOf, question, single } from '../testing/notices';
import { Beaten, carriesNote, Declined, failureOf, mayRetry, newKey, sendReply } from './send';

const KEY = 'notice-1';

/** What the shell is asked once `reply` goes, with `result` for its answer. */
async function sent(notice: DeskNotice, reply: Reply, result: unknown = { outcome: 'done' }) {
  const shell = new FakeShell();
  const methods = ['chat.command', 'crew.boardPost', 'crew.mergeTasks', 'crew.landGoal'] as const;
  for (const method of methods) shell.answer(method, () => result);
  const outcome = await sendReply(shell, notice, reply, KEY);
  return { outcome, calls: shell.calls };
}

const plan = noticeOf('p', {
  kind: 'plan',
  text: '1. Look',
  // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
  then: 'acceptEdits',
});
const toCrew = (answer: DeskNoticeAnswer, body: DeskNoticeBody = { kind: 'report', text: 'hi' }) =>
  noticeOf('c', body, { answer });

describe('an answer goes the way the app’s own pages send theirs', () => {
  const card = (notice: DeskNotice, answer: unknown) => ({
    method: 'chat.command',
    params: { chat, key: KEY, action: { kind: 'answer', card: `card-${notice.id}`, answer } },
  });
  const q = question('q', single);
  const a = approval('a');
  const session = noticeOf('s', { kind: 'subSession', title: 'Export', text: 'Write it' });

  it.each<[string, DeskNotice, Reply, unknown, string]>([
    [
      'options',
      q,
      { kind: 'answers', answers: [{ labels: ['SQLite'] }] },
      { kind: 'question', answers: [{ labels: ['SQLite'] }] },
      'answered',
    ],
    ['a yes', a, { kind: 'allow', note: '' }, { kind: 'permission', decision: 'allow' }, 'allowed'],
    ['a no', a, { kind: 'deny', note: '' }, { kind: 'permission', decision: 'deny' }, 'denied'],
    [
      'a no with a reason',
      a,
      { kind: 'deny', note: 'not on Fridays' },
      { kind: 'permission', decision: 'deny', note: 'not on Fridays' },
      'denied',
    ],
    [
      'the start of a plan, in the mode the app would take',
      plan,
      { kind: 'startPlan' },
      // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
      { kind: 'plan', decision: { kind: 'approve', then: 'acceptEdits' } },
      'started',
    ],
    [
      'more planning',
      plan,
      { kind: 'keepPlanning', note: 'smaller steps' },
      { kind: 'plan', decision: { kind: 'keepPlanning', note: 'smaller steps' } },
      'kept',
    ],
    [
      'a new session',
      session,
      { kind: 'startSession' },
      { kind: 'subSession', isStarted: true },
      'starting',
    ],
    [
      'no new session',
      session,
      { kind: 'skipSession' },
      { kind: 'subSession', isStarted: false },
      'skipped',
    ],
  ])('in a conversation: %s', async (_, notice, reply, answer, outcome) => {
    expect(await sent(notice, reply)).toEqual({ outcome, calls: [card(notice, answer)] });
  });

  it('to a conversation as a message of its own', async () => {
    const notice = toCrew({ kind: 'chat', chat }, { kind: 'chatFinished' });
    const { calls } = await sent(notice, { kind: 'say', text: 'and the list page' });
    expect(calls).toEqual([
      {
        method: 'chat.command',
        params: {
          chat,
          key: KEY,
          action: { kind: 'send', text: 'and the list page', images: [], when: 'queue' },
        },
      },
    ]);
  });

  it.each<[DeskNoticeAnswer, Reply, MethodName, unknown]>([
    [
      { kind: 'crewQuestion', task: 't', question: 'q' },
      { kind: 'answers', answers: [{ labels: ['A', 'B'], other: 'C' }, { labels: ['D'] }] },
      'crew.answer',
      { task: 't', question: 'q', answer: 'A, B, C\nD' },
    ],
    [
      { kind: 'crewApproval', task: 't', question: 'q' },
      { kind: 'allow', note: 'once' },
      'crew.approve',
      { task: 't', question: 'q', approve: true, note: 'once' },
    ],
    [
      { kind: 'crewApproval', task: 't', question: 'q' },
      { kind: 'deny', note: '' },
      'crew.approve',
      { task: 't', question: 'q', approve: false },
    ],
    [
      { kind: 'crewAsk', goal: 'g', ask: 'a' },
      { kind: 'say', text: 'yes' },
      'crew.answerAsk',
      { goal: 'g', ask: 'a', answer: 'yes' },
    ],
    [
      { kind: 'crewAsk', goal: 'g', ask: 'a' },
      { kind: 'gotIt' },
      'crew.dismissAsk',
      { goal: 'g', ask: 'a' },
    ],
    [
      { kind: 'crewThread', goal: 'g', thread: 'p1' },
      { kind: 'say', text: 'yes' },
      'crew.boardPost',
      { goal: 'g', thread: 'p1', kind: 'answer', text: 'yes' },
    ],
    [
      { kind: 'crewGoal', goal: 'g' },
      { kind: 'say', text: 'go on' },
      'crew.sendGoal',
      { goal: 'g', key: KEY, text: 'go on' },
    ],
  ])('to the crew: %o', async (answer, reply, method, params) => {
    expect((await sent(toCrew(answer), reply)).calls).toEqual([{ method, params }]);
  });

  it('and nothing else is ever sent', async () => {
    const wrong: [DeskNotice, Reply][] = [
      [approval('a'), { kind: 'merge' }],
      [plan, { kind: 'say', text: 'x' }],
      [approval('a'), { kind: 'startPlan' }],
      [toCrew({ kind: 'crewMerge', goal: 'g' }), { kind: 'allow', note: '' }],
      [toCrew({ kind: 'crewHandIn', task: 't' }), { kind: 'allow', note: '' }],
      [toCrew({ kind: 'crewApproval', task: 't', question: 'q' }), { kind: 'gotIt' }],
      [toCrew({ kind: 'crewAsk', goal: 'g', ask: 'a' }), { kind: 'allow', note: '' }],
      [approval('a', { answer: undefined }), { kind: 'allow', note: '' }],
    ];
    for (const [notice, reply] of wrong) {
      const shell = new FakeShell();
      await expect(sendReply(shell, notice, reply, KEY)).rejects.toBeInstanceOf(Declined);
      expect(shell.calls).toEqual([]);
    }
  });
});

describe('an answer the daemon would refuse for its length', () => {
  it.each<[string, DeskNotice, Reply]>([
    ['a reason', approval('a'), { kind: 'deny', note: '字'.repeat(2001) }],
    [
      'an answer',
      question('q', single),
      { kind: 'answers', answers: [{ labels: [], other: '字'.repeat(2001) }] },
    ],
    [
      'a note to the crew, in bytes',
      toCrew({ kind: 'crewApproval', task: 't', question: 'q' }),
      { kind: 'allow', note: '字'.repeat(6000) },
    ],
  ])('stays here: %s', async (_, notice, reply) => {
    const shell = new FakeShell();
    const failure = await sendReply(shell, notice, reply, KEY).catch(failureOf);
    expect(failure).toEqual({ kind: 'problem', problem: 'tooLong' });
    expect(shell.calls).toEqual([]);
  });
});

describe('what came of it', () => {
  const merge = toCrew({ kind: 'crewMerge', goal: 'g' }, { kind: 'merge' });
  const handIn = toCrew({ kind: 'crewHandIn', task: 't' }, { kind: 'handIn', text: 'just test' });
  const caught = (promise: Promise<unknown>) => promise.then(() => null, failureOf);

  it('is that somebody was first', async () => {
    const reply = { kind: 'allow', note: '' } as const;
    await expect(sent(approval('a'), reply, { outcome: 'alreadyAnswered' })).rejects.toBeInstanceOf(
      Beaten,
    );
    for (const reason of ['answered', 'ended', 'notice_gone']) {
      const error = new DaemonError(apiError('invalid_request', reason, { reason }));
      expect(failureOf(error)).toEqual({ kind: 'beaten' });
    }
    expect(failureOf(new DaemonError(apiError('not_found', 'gone')))).toEqual({ kind: 'beaten' });
  });

  it('is that nothing was passed on, when the thread still waits for the person', async () => {
    const thread = toCrew({ kind: 'crewThread', goal: 'g', thread: 'p1' });
    const reply = { kind: 'say', text: 'yes' } as const;
    expect(await caught(sent(thread, reply, { state: 'with_lead', isForYou: true }))).toEqual({
      kind: 'problem',
      problem: 'other',
    });
    expect(await sent(thread, reply, { state: 'answered' })).toMatchObject({ outcome: 'sent' });
  });

  it('is what keeps a goal from being merged', async () => {
    const landing = (problem?: string) => ({ landing: { state: 'blocked', problem } });
    expect(await sent(merge, { kind: 'merge' }, { landing: { state: 'landing' } })).toMatchObject({
      outcome: 'merging',
    });
    for (const problem of ['dirty', 'branch_changed', 'conflict', 'git']) {
      const failure = await caught(sent(merge, { kind: 'merge' }, landing(problem)));
      expect(failure).toEqual({ kind: 'problem', problem });
    }
    expect(await caught(sent(merge, { kind: 'merge' }, landing('ask_first')))).toEqual({
      kind: 'problem',
      problem: 'other',
    });
  });

  it('is what keeps a task from being handed in', async () => {
    const reply = { kind: 'handIn' } as const;
    expect(await sent(handIn, reply, [{ result: 'handed_in' }])).toMatchObject({
      outcome: 'handedIn',
    });
    expect(await caught(sent(handIn, reply, [{ result: 'conflict' }]))).toMatchObject({
      problem: 'conflict',
    });
    const refused = (reason: string) => [{ result: 'refused', reason }];
    expect(await caught(sent(handIn, reply, refused(notes.paused)))).toMatchObject({
      problem: 'paused',
    });
    expect(await caught(sent(handIn, reply, refused(notes.verifying)))).toMatchObject({
      problem: 'handIn',
    });
    expect(await caught(sent(handIn, reply, []))).toMatchObject({ problem: 'handIn' });
  });

  it.each([
    ['invalid_request', 'operated', 'operated', false],
    ['invalid_request', 'open_the_app', 'appOnly', false],
    ['invalid_request', 'expired', 'expired', false],
    ['invalid_request', 'queueFull', 'queueFull', true],
    ['invalid_request', 'git', 'git', false],
    ['invalid_request', 'paused', 'paused', false],
    ['disconnected', undefined, 'offline', true],
    ['busy', undefined, 'busy', true],
    ['internal', undefined, 'other', true],
  ] as const)('is a problem to tell: %s, %s', (code, reason, problem, isWorthMore) => {
    const error = new DaemonError(apiError(code, 'no', reason ? { reason } : undefined));
    expect(failureOf(error)).toEqual({ kind: 'problem', problem });
    expect(mayRetry(problem)).toBe(isWorthMore);
  });

  it('is nothing at all when it came too soon', () => {
    const error = new DaemonError(apiError('invalid_request', 'soon', { reason: 'too_soon' }));
    expect(failureOf(error)).toEqual({ kind: 'early' });
  });
});

describe('the rest of an answer', () => {
  it('carries words with a yes only to the crew', () => {
    expect(carriesNote({ kind: 'crewApproval', task: 't', question: 'q' })).toBe(true);
    expect(carriesNote({ kind: 'chatCard', chat, card: 'c' })).toBe(false);
    expect(carriesNote(undefined)).toBe(false);
  });

  it('has a key of its own, in letters the daemon takes', () => {
    const keys = Array.from({ length: 20 }, newKey);
    expect(new Set(keys).size).toBe(20);
    for (const key of keys) expect(key).toMatch(/^[A-Za-z0-9_-]{1,64}$/);
  });
});
