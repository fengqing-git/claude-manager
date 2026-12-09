import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import { applyEvent } from './events';
import { queryKeys } from './queryKeys';
import type { CrewCounts, CrewGoal, CrewTask, CrewTaskDetail, CrewTaskPage } from './types';

const PROJECT = 'g1cmdv';

function task(patch: Partial<CrewTask> = {}): CrewTask {
  return {
    id: 't00001',
    goal: 'o1role',
    project: PROJECT,
    title: '登入頁介面',
    member: 'm00001',
    memberName: '前端',
    worker: { agent: 'a1cx' },
    workerName: 'Codex',
    state: 'working',
    next: 'member',
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    createdAt: '2026-12-01T10:00:00Z',
    since: '2026-12-01T10:00:00Z',
    ...patch,
  };
}

function client() {
  return new QueryClient({ defaultOptions: { queries: { retry: false } } });
}

const closedPages = (tasks: CrewTask[]) => ({
  pages: [{ tasks, total: tasks.length } satisfies CrewTaskPage],
  pageParams: [undefined],
});

describe('crew.task', () => {
  it('changes an open task in place and puts a new one in order', () => {
    const queries = client();
    const key = queryKeys.crewOpenTasks(PROJECT);
    queries.setQueryData(key, [task()]);
    applyEvent(queries, { event: 'crew.task', data: task({ state: 'done', next: 'lead' }) });
    applyEvent(queries, {
      event: 'crew.task',
      data: task({ id: 't00002', createdAt: '2026-12-01T11:00:00Z' }),
    });
    expect(queries.getQueryData<CrewTask[]>(key)?.map((each) => [each.id, each.state])).toEqual([
      ['t00002', 'working'],
      ['t00001', 'done'],
    ]);
  });

  it('takes a closed task off the open ones and reads the closed ones again', () => {
    const queries = client();
    const open = queryKeys.crewOpenTasks(PROJECT);
    const closed = queryKeys.crewClosedTasks(PROJECT, 'o1role', '');
    queries.setQueryData(open, [task()]);
    queries.setQueryData(closed, closedPages([]));
    const by = { how: 'merged' as const, by: 'lead' as const, at: '2026-12-01T12:00:00Z' };
    applyEvent(queries, {
      event: 'crew.task',
      data: task({ state: 'closed', next: 'nobody', closed: by }),
    });
    expect(queries.getQueryData(open)).toEqual([]);
    expect(queries.getQueryState(closed)?.isInvalidated).toBe(true);
  });

  it('brings a closed task that goes on back to the open ones', () => {
    const queries = client();
    const open = queryKeys.crewOpenTasks(PROJECT);
    const closed = queryKeys.crewClosedTasks(PROJECT, null, '');
    queries.setQueryData(open, []);
    queries.setQueryData(closed, closedPages([task({ state: 'closed' })]));
    applyEvent(queries, { event: 'crew.task', data: task() });
    expect(queries.getQueryData<CrewTask[]>(open)).toHaveLength(1);
    expect(queries.getQueryState(closed)?.isInvalidated).toBe(true);
  });

  it('reads an open detail again only when its report or files may have changed', () => {
    const queries = client();
    const key = queryKeys.crewTask('t00001');
    const detail: CrewTaskDetail = { task: task(), spec: 's', files: [], history: [] };
    queries.setQueryData(key, detail);
    const activity = { kind: 'thinking' as const, since: '2026-12-01T10:01:00Z' };
    applyEvent(queries, { event: 'crew.task', data: task({ activity }) });
    expect(queries.getQueryData<CrewTaskDetail>(key)?.task.activity).toEqual(activity);
    expect(queries.getQueryState(key)?.isInvalidated).toBe(false);
    applyEvent(queries, { event: 'crew.task', data: task({ state: 'done' }) });
    expect(queries.getQueryState(key)?.isInvalidated).toBe(true);
  });
});

function goal(counts: Partial<CrewCounts> = {}): CrewGoal {
  return {
    id: 'o1role',
    project: PROJECT,
    title: '登入頁',
    folder: '/work',
    state: 'running',
    counts: {
      needsYou: 0,
      working: 1,
      waiting: 0,
      forLead: 0,
      closed: 2,
      landed: 1,
      unlanded: 0,
      unmerged: 1,
      ...counts,
    },
    createdAt: '2026-12-01T10:00:00Z',
    updatedAt: '2026-12-01T10:00:00Z',
  };
}

describe('crew.goal', () => {
  it('reads the flow and the lists by result again only when its counts change', () => {
    const queries = client();
    const flow = queryKeys.crewFlow(PROJECT, 'o1role');
    const landed = queryKeys.crewResultTasks(PROJECT, 'o1role', 'landed', '');
    const closed = queryKeys.crewClosedTasks(PROJECT, 'o1role', '');
    queries.setQueryData(queryKeys.crewGoals(PROJECT), [goal()]);
    queries.setQueryData(flow, { goal: 'o1role' });
    queries.setQueryData(landed, closedPages([]));
    queries.setQueryData(closed, closedPages([]));
    applyEvent(queries, { event: 'crew.goal', data: { ...goal(), title: '新標題' } });
    expect(queries.getQueryState(flow)?.isInvalidated).toBe(false);
    expect(queries.getQueryState(landed)?.isInvalidated).toBe(false);
    applyEvent(queries, { event: 'crew.goal', data: goal({ working: 0, waiting: 1 }) });
    expect(queries.getQueryState(flow)?.isInvalidated).toBe(true);
    expect(queries.getQueryState(landed)?.isInvalidated).toBe(true);
    expect(queries.getQueryState(closed)?.isInvalidated).toBe(false);
    applyEvent(queries, { event: 'crew.goal', data: goal({ landed: 2, unmerged: 0 }) });
    expect(queries.getQueryState(closed)?.isInvalidated).toBe(true);
  });

  it('reads the flow again when what waits for the person changes', () => {
    const queries = client();
    const flow = queryKeys.crewFlow(PROJECT, 'o1role');
    queries.setQueryData(flow, { goal: 'o1role' });
    applyEvent(queries, { event: 'crew.inbox', data: { project: PROJECT, items: [] } });
    expect(queries.getQueryState(flow)?.isInvalidated).toBe(true);
  });
});

it('forgets what a removed project had', () => {
  const queries = client();
  queries.setQueryData(queryKeys.crewProjects, [{ id: PROJECT }]);
  queries.setQueryData(queryKeys.crewOpenTasks(PROJECT), [task()]);
  applyEvent(queries, { event: 'crew.projectRemoved', data: { id: PROJECT } });
  expect(queries.getQueryData(queryKeys.crewProjects)).toEqual([]);
  expect(queries.getQueryData(queryKeys.crewOpenTasks(PROJECT))).toBeUndefined();
});
