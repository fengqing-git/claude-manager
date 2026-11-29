import { describe, expect, it } from 'vitest';
import {
  acceptedOf,
  createdTasksOf,
  factoryOf,
  helpersOf,
  historyOf,
  messageSentOf,
  taskAnswerOf,
  taskListOf,
  taskRef,
  waitResultOf,
} from './toolResult';

const json = (value: unknown) => JSON.stringify(value);

describe('work-order tool answers', () => {
  it('read a task after a change, with what an acceptance set free', () => {
    const answer = taskAnswerOf(
      json({
        id: 'T-0012',
        job: 't7k2a',
        title: '修正登入',
        state: 'done',
        priority: 'high',
        helper: 'Lucky',
        round: 1,
        unblocked: ['T-0013', 'nonsense id'],
      }),
    );
    expect(answer).toEqual({
      id: 'T-0012',
      job: 't7k2a',
      title: '修正登入',
      state: 'done',
      priority: 'high',
      helper: 'Lucky',
      round: 1,
      unblocked: ['T-0013'],
    });
    expect(taskAnswerOf('{"error":"there is no task T-9"}')).toBeNull();
    expect(taskAnswerOf('not json')).toBeNull();
  });

  it('read the tasks a call created and whether dispatching is paused', () => {
    const created = createdTasksOf(
      json({
        jobs: [
          { job: 't7k2a', id: 'T-0001', title: 'A', priority: 'urgent', state: 'queued' },
          { job: 'bad', id: 'T-0002', title: 'B', priority: 'normal', state: 'queued' },
        ],
        note: 'The factory is paused: these tasks start once the user switches it on.',
      }),
    );
    expect(created?.tasks.map((task) => task.id)).toEqual(['T-0001']);
    expect(created?.isFactoryPaused).toBe(true);
  });

  it('read a list, the factory and a wait, with who a question waits on', () => {
    const list = taskListOf(
      json({
        tasks: [
          {
            id: 'T-0003',
            title: 'C',
            state: 'waiting_answer',
            priority: 'low',
            question: 'asks the user (the user answers it in Claude Manager)',
          },
          { id: 'T-0004', title: 'D', state: 'made_up', priority: 'normal' },
        ],
        more: 12,
      }),
    );
    expect(list?.tasks.map((task) => [task.id, task.state, task.asks])).toEqual([
      ['T-0003', 'waiting_answer', 'owner'],
      ['T-0004', null, undefined],
    ]);
    expect(list?.more).toBe(12);

    const factory = factoryOf(
      json({ factory: 'paused', counts: { queued: 9, done: 2, bogus: 1 }, review: ['T-0005'] }),
    );
    expect(factory).toEqual({
      isRunning: false,
      counts: { queued: 9, done: 2 },
      review: ['T-0005'],
      next: [],
    });

    const wait = waitResultOf(
      json({
        jobs: [{ id: 'T-0006', job: 't6aaa', title: 'F', state: 'review', priority: 'normal' }],
        helperMessages: [
          {
            id: 'T-0006',
            job: 't6aaa',
            helper: 'Lucky',
            text: '好了',
            sentAt: '2026-11-25T03:52:10Z',
            minutesAgo: 3,
          },
        ],
        userMessages: [
          {
            id: 'T-0006',
            job: 't6aaa',
            helper: 'Lucky',
            text: '改用 pnpm',
            sentAt: '2026-11-25T03:50:00Z',
            minutesAgo: 5,
          },
          { id: 'T-0006', job: 't6aaa', helper: 'Lucky', text: '   ' },
        ],
        notFound: ['T-0007'],
      }),
    );
    expect(wait?.messages).toEqual([
      { id: 'T-0006', job: 't6aaa', helper: 'Lucky', text: '好了', sentAt: '2026-11-25T03:52:10Z' },
    ]);
    // What the user told a helper is kept apart from what the helpers wrote; empty ones go.
    expect(wait?.userMessages).toEqual([
      {
        id: 'T-0006',
        job: 't6aaa',
        helper: 'Lucky',
        text: '改用 pnpm',
        sentAt: '2026-11-25T03:50:00Z',
      },
    ]);
    expect(wait?.notFound).toEqual(['T-0007']);
    expect(waitResultOf(json({ jobs: [] }))?.userMessages).toEqual([]);
  });

  it('read an accept of several: each task in its order, accepted or why not', () => {
    const accepted = acceptedOf(
      json({
        results: [
          {
            id: 'T-0012',
            job: 't7k2a',
            title: '登入頁',
            state: 'done',
            priority: 'normal',
            accepted: true,
          },
          { job: 'T-0013', accepted: false, error: 'cannot accept a task that is working' },
          { accepted: false, error: 'no name' },
        ],
        accepted: 1,
        refused: 2,
        unblocked: ['T-0014'],
      }),
    );
    expect(accepted?.accepted).toBe(1);
    expect(accepted?.refused).toBe(1);
    expect(accepted?.unblocked).toEqual(['T-0014']);
    expect(accepted?.results[0]).toMatchObject({
      isAccepted: true,
      line: { id: 'T-0012', job: 't7k2a', title: '登入頁', state: 'done' },
    });
    expect(accepted?.results[1]).toEqual({
      isAccepted: false,
      ref: 'T-0013',
      error: 'cannot accept a task that is working',
    });
    // One task accepted the old way is not this shape.
    expect(acceptedOf(json({ id: 'T-0012', job: 't7k2a', title: 'x', state: 'done' }))).toBeNull();
  });

  it('read a history with its runs, reviews, questions and answers', () => {
    const history = historyOf(
      json({
        id: 'T-0008',
        task: '…',
        entries: [
          { kind: 'created', by: 'main_account', priority: 'normal', at: '2026-11-18T00:00:00Z' },
          {
            kind: 'run',
            helper: 'Lucky',
            cause: 'task',
            outcome: 'review',
            workedSeconds: 600,
            endedAt: 'x',
            commits: ['a', 'b'],
          },
          {
            kind: 'review',
            round: 1,
            by: 'main_account',
            verdict: 'sent_back',
            text: '補測試',
            at: 'y',
          },
          {
            kind: 'question',
            question: { to: 'owner', kind: 'decision', question: '要哪個？' },
            at: 'z',
          },
          { kind: 'answer', by: 'user', text: '第一個', at: 'w' },
          { kind: 'unknown' },
        ],
      }),
    );
    expect(history?.entries.map((entry) => entry.kind)).toEqual([
      'created',
      'run',
      'review',
      'question',
      'answer',
    ]);
    expect(history?.entries[1]).toMatchObject({ commits: 2, workedSeconds: 600 });
    expect(history?.entries[2]).toMatchObject({ isAccepted: false, text: '補測試' });
    expect(history?.entries[4]).toMatchObject({ isLeader: false, text: '第一個' });
  });

  it('read helpers and a message that went to a worker', () => {
    expect(
      helpersOf(
        json({
          helpers: [
            {
              type: 'account',
              account: 'Lucky',
              command: 'claude3',
              state: 'running',
              activeJobs: 1,
              concurrency: 2,
            },
            {
              type: 'agent',
              agent: 'Codex',
              kind: 'codex',
              available: false,
              activeJobs: 0,
              concurrency: 1,
            },
          ],
        }),
      ),
    ).toEqual([
      { name: 'Lucky', isAgent: false, detail: 'claude3', isReady: true, active: 1, limit: 2 },
      { name: 'Codex', isAgent: true, detail: 'codex', isReady: false, active: 0, limit: 1 },
    ]);
    expect(messageSentOf(json({ job: 't7k2a', message: 'm1', state: 'delivered' }))).toEqual({
      job: 't7k2a',
      delivery: 'delivered',
    });
  });

  it('take task names as the main account writes them', () => {
    expect(taskRef('t-12')).toBe('T-12');
    expect(taskRef('T-0042')).toBe('T-0042');
    expect(taskRef('t7k2a')).toBe('t7k2a');
    expect(taskRef('rm -rf /')).toBeNull();
  });
});
