// The mock's `crew.flow`, which the preview and the card's tests read: as the daemon tells it.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { latestMockCrew, type MockCrew } from '@/ipc/mock/crew';
import { crewIds, goalIds } from '@/ipc/mock/crew/samples';
import type { CrewTask } from '@/ipc/types';

const MINUTE = 60_000;
const ago = (minutes: number) => new Date(Date.now() - minutes * MINUTE).toISOString();

function open() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const crew = latestMockCrew();
  if (!crew) throw new Error('the mock has no crew');
  const flow = () => connection.client.call('crew.flow', { goal: goalIds.signIn });
  return { connection, crew, flow };
}

type Patch = Partial<CrewTask> & Pick<CrewTask, 'state' | 'next' | 'since'>;

/** The goal's tasks become these alone, each a copy of a sample task as `patch` says. */
function onlyTasks(crew: MockCrew, patches: Readonly<Record<string, Patch>>): void {
  const sample = crew.task('t00002');
  const tasks = Object.entries(patches).map(([id, patch]) => {
    const task = structuredClone(sample);
    delete task.question;
    delete task.wait;
    delete task.closed;
    delete task.handIn;
    delete task.settledAt;
    return { ...task, id, goal: goalIds.signIn, ...patch };
  });
  crew.tasks.splice(0, crew.tasks.length, ...tasks);
  crew.lineups.splice(0, crew.lineups.length);
}

beforeEach(() => {
  const noon = new Date();
  noon.setHours(12, 0, 0, 0);
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(noon);
});

afterEach(() => {
  vi.useRealTimers();
});

describe('the mock’s crew.flow', () => {
  it('ranks where tasks wait by how long all of it waits, and counts what waits to land', async () => {
    const { crew, flow } = open();
    const today = new Date();
    today.setHours(9, 0, 0, 0);
    const yesterday = new Date(today);
    yesterday.setDate(yesterday.getDate() - 1);
    const merged = (at: string, landedAt?: string) =>
      ({ how: 'merged', by: 'lead', at, ...(landedAt ? { landedAt } : {}) }) as const;
    onlyTasks(crew, {
      a: { state: 'waiting', next: 'itself', since: ago(10), wait: { reason: 'seat' } },
      b: { state: 'waiting', next: 'itself', since: ago(20), wait: { reason: 'resting' } },
      c: { state: 'stopped', next: 'lead', since: ago(600) },
      d: {
        state: 'asking',
        next: 'you',
        since: ago(30),
        question: { id: 'q9', text: '要哪一個？', to: 'you', at: ago(5) },
      },
      e: {
        state: 'waiting',
        next: 'itself',
        since: ago(900),
        wait: { reason: 'dependency', tasks: ['a'] },
      },
      f: {
        state: 'closed',
        next: 'nobody',
        since: ago(300),
        settledAt: ago(360),
        closed: merged(ago(300)),
      },
      g: {
        state: 'closed',
        next: 'nobody',
        since: ago(200),
        closed: merged(ago(200), today.toISOString()),
      },
      h: {
        state: 'closed',
        next: 'nobody',
        since: ago(2000),
        closed: merged(ago(2000), yesterday.toISOString()),
      },
      i: {
        state: 'closed',
        next: 'nobody',
        since: ago(100),
        closed: { how: 'discarded', by: 'lead', at: ago(100) },
      },
      j: { state: 'done', next: 'lead', since: ago(40), settledAt: ago(40) },
      k: {
        state: 'done',
        next: 'itself',
        since: ago(180),
        settledAt: ago(200),
        handIn: { state: 'queued', at: ago(180) },
      },
    });
    const goal = crew.goal(goalIds.signIn);
    delete goal.asks;
    delete goal.menuSince;
    delete goal.cardSince;

    const said = await flow();
    expect(said).toMatchObject({ goal: goalIds.signIn, landedToday: 1, landedYesterday: 1 });
    expect(said.stages).toEqual([
      { step: 'lead', count: 2, oldest: ago(600) },
      { step: 'land', count: 1, oldest: ago(300) },
      { step: 'queue', count: 1, oldest: ago(180) },
      { step: 'start', count: 2, oldest: ago(20) },
      { step: 'you', count: 1, oldest: ago(5) },
    ]);
    // f, j and k: on average done since 200 minutes ago.
    expect(said.queue).toBe(3);
    expect(said.queueSince).toBe(ago(200));
    expect(said.branch).toBeUndefined();
  });

  it('counts what waits for the person about the goal and is no task’s', async () => {
    const { crew, flow } = open();
    const before = (await flow()).stages.find((stage) => stage.step === 'you')?.count ?? 0;
    const goal = crew.goal(goalIds.signIn);
    goal.asks = [{ id: 'k00009', goal: goal.id, kind: 'question', text: '好嗎？', at: ago(500) }];
    const after = await flow();
    expect(after.stages.find((stage) => stage.step === 'you')).toMatchObject({
      count: before + 1,
      oldest: ago(500),
    });
  });

  it('waits for the work branch as long as the goal’s results say so', async () => {
    const { connection, crew, flow } = open();
    crew.showOps();
    const said = await flow();
    const goals = await connection.client.call('crew.goals', { project: crewIds.app });
    const goal = goals.find((each) => each.id === goalIds.signIn);
    expect(said.queue).toBeGreaterThan(0);
    expect(said.queue).toBe(goal?.counts.unlanded);
  });

  it('reads the work branch as the status command last said it', async () => {
    const { crew, flow } = open();
    expect((await flow()).branch).toBeUndefined();
    crew.showOps();
    const checked = crew.task('th0001').handIn?.checkedAt;
    // A hand-in was turned away a few minutes ago.
    expect((await flow()).branch).toEqual({ state: 'red', at: checked });
    const rejected = crew.task('th0002').handIn;
    if (rejected) rejected.at = ago(2 * 24 * 60);
    expect((await flow()).branch).toEqual({ state: 'green', at: checked });
  });
});
