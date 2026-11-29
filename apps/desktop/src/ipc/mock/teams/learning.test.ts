import { afterEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '../../errors';
import type { ApiError, DaemonEvent, TeamMatrixCell } from '../../types';
import { HOME, ids } from '../fixtures';
import { createMockConnection } from '../index';
import { latestMockTeams, type MockTeams } from './index';
import { integrationIds } from './integrationSamples';
import { learningIds } from './learningSamples';
import { teamIds } from './samples';

async function refusal(promise: Promise<unknown>): Promise<ApiError | null> {
  try {
    await promise;
  } catch (error) {
    if (error instanceof DaemonError) return error.apiError;
    throw error;
  }
  return null;
}

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  vi.useRealTimers();
});

/** The quiet mock with the board's tasks and phase 2's and 3's samples. */
function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  dispose = connection.dispose;
  const teams = latestMockTeams() as MockTeams;
  teams.seedSampleJobs();
  teams.seedIntegrationSamples();
  teams.seedLearningSamples();
  const events: DaemonEvent[] = [];
  connection.client.subscribe((event) => events.push(event));
  return { ...connection, teams, events };
}

const FOLDER = `${HOME}/Developer/claude-manager`;

const cells = (...list: [TeamMatrixCell['platform'], string][]): TeamMatrixCell[] =>
  list.map(([platform, check]) => ({ platform, check }));

describe('the mock’s acceptance matrices', () => {
  it('lists each goal’s matrix with its latest results, and refuses an unknown team', async () => {
    const { client } = setup();
    const matrices = await client.call('teams.goalMatrices', { team: teamIds.app });
    expect(matrices.map((one) => [one.goal, one.setBy, one.cells.length])).toEqual([
      [learningIds.goal, 'leader', 5],
    ]);
    expect(matrices[0]?.results).toHaveLength(6);
    expect((await refusal(client.call('teams.goalMatrices', { team: 'gnone1' })))?.code).toBe(
      'not_found',
    );
  });

  it('refuses each fault of the cells by its reason and the cell at fault', async () => {
    const { client } = setup();
    const set = (list: TeamMatrixCell[], goal: string = integrationIds.goal) =>
      refusal(client.call('teams.setGoalMatrix', { goal, cells: list }));
    const reason = async (list: TeamMatrixCell[]) => {
      const error = await set(list);
      return [error?.params?.reason, error?.params?.index];
    };
    expect(await reason(cells(['linux', 'Lint']))).toEqual(['bad_id', '0']);
    expect(await reason(cells(['linux', 'lint'], ['linux', 'smoke']))).toEqual([
      'unknown_check',
      '1',
    ]);
    expect(await reason(cells(['mac', 'lint'], ['mac', 'lint']))).toEqual(['repeated', '1']);
    expect(await reason(cells(['linux', 'mac-build']))).toEqual(['platform_mismatch', '0']);
    expect(await reason(cells(['windows', 'lint']))).toEqual(['platform_unavailable', '0']);
    const many = Array.from({ length: 17 }, () => ({ platform: 'linux' as const, check: 'lint' }));
    expect(await reason(many)).toEqual(['too_many', undefined]);
    const field = await set(cells(['linux', 'lint']), 'not-a-goal');
    expect([field?.code, field?.params?.field]).toEqual(['invalid_request', 'goal']);
    expect((await set(cells(['linux', 'lint']), 'onone1'))?.code).toBe('not_found');
  });

  it('keeps the same cells as they are, without an event', async () => {
    const { client, events } = setup();
    const [before] = await client.call('teams.goalMatrices', { team: teamIds.app });
    const same = await client.call('teams.setGoalMatrix', {
      goal: learningIds.goal,
      cells: before?.cells ?? [],
    });
    expect(same.results).toHaveLength(6);
    expect(same.setBy).toBe('leader');
    expect(events.filter((event) => event.event === 'teams.goalMatrix')).toEqual([]);
  });

  it('clears the results of changed cells and runs the final acceptance again', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'], shouldAdvanceTime: true });
    const { client, events } = setup();
    const changed = await client.call('teams.setGoalMatrix', {
      goal: learningIds.goal,
      cells: cells(['linux', 'unit'], ['mac', 'unit']),
    });
    expect(changed).toMatchObject({
      setBy: 'user',
      cells: cells(['linux', 'unit'], ['mac', 'unit']),
    });
    expect(changed.results).toBeUndefined();
    expect(events.find((event) => event.event === 'teams.goalMatrix')).toBeDefined();
    const [integration] = (await client.call('teams.integrations', { team: teamIds.app })).filter(
      (one) => one.goal === learningIds.goal,
    );
    expect(integration?.state).toBe('checking');
    await vi.advanceTimersByTimeAsync(3000);
    const [ran] = await client.call('teams.goalMatrices', { team: teamIds.app });
    // Its cells, then the project's own final checks no cell names, each where it runs.
    expect(ran?.results?.map((one) => `${one.platform}/${one.check}/${one.outcome}`)).toEqual([
      'linux/unit/passed',
      'mac/unit/passed',
      'linux/e2e/passed',
      'mac/mac-build/passed',
    ]);
    const after = (await client.call('teams.integrations', { team: teamIds.app })).find(
      (one) => one.goal === learningIds.goal,
    );
    expect(after?.state).toBe('passed');
    expect(after?.lastCheck).toMatchObject({ when: 'final', outcome: 'passed' });
  });

  it('runs the project’s task checks at the end when it has no final ones, skipping what it cannot run', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'], shouldAdvanceTime: true });
    const { client } = setup();
    const check = (id: string, when: ('task' | 'final')[], platform?: 'windows') => ({
      id,
      command: `just ${id}`,
      timeoutMinutes: 10,
      when,
      ...(platform ? { platform } : {}),
    });
    // A list from the old single command, and a check only a Windows PC runs: it has a final
    // check, so the task checks are only that.
    await client.call('teams.setProject', {
      team: teamIds.app,
      folder: FOLDER,
      checks: [check('default', ['task']), check('lint', ['task'])],
    });
    await client.call('teams.setGoalMatrix', {
      goal: learningIds.goal,
      cells: cells(['mac', 'lint']),
    });
    await vi.advanceTimersByTimeAsync(3000);
    const [ran] = await client.call('teams.goalMatrices', { team: teamIds.app });
    // A Mac cell for lint does not cover its Linux run: both task checks still run there.
    expect(ran?.results?.map((one) => `${one.platform}/${one.check}`)).toEqual([
      'mac/lint',
      'linux/default',
      'linux/lint',
    ]);
    await client.call('teams.setProject', {
      team: teamIds.app,
      folder: FOLDER,
      checks: [
        check('default', ['task']),
        check('lint', ['task']),
        check('e2e', ['final']),
        check('installer', ['final'], 'windows'),
      ],
    });
    const integration = (await client.call('teams.integrations', { team: teamIds.app })).find(
      (one) => one.goal === learningIds.goal,
    );
    expect(integration?.state).toBe('passed');
    await client.call('teams.setGoalMatrix', {
      goal: learningIds.goal,
      cells: cells(['linux', 'lint']),
    });
    await vi.advanceTimersByTimeAsync(3000);
    const [again] = await client.call('teams.goalMatrices', { team: teamIds.app });
    expect(again?.results?.map((one) => `${one.platform}/${one.check}`)).toEqual([
      'linux/lint',
      'linux/e2e',
    ]);
  });

  it('removes the matrix when no cell is left, telling every client so', async () => {
    const { client, events } = setup();
    const removed = await client.call('teams.setGoalMatrix', { goal: learningIds.goal, cells: [] });
    expect(removed.cells).toEqual([]);
    expect(await client.call('teams.goalMatrices', { team: teamIds.app })).toEqual([]);
    const event = events.find((one) => one.event === 'teams.goalMatrix');
    expect(event?.event === 'teams.goalMatrix' && event.data.cells).toEqual([]);
  });
});

describe('the mock’s records', () => {
  it('answers each member’s record by class and kind, with what dispatch makes of it', async () => {
    const { client } = setup();
    const stats = await client.call('teams.outcomes', { team: teamIds.app });
    const of = (worker: string, kind: string) =>
      stats.find(
        (one) =>
          ('agent' in one.worker ? one.worker.agent : one.worker.account) === worker &&
          one.kind === kind,
      );
    // Gemini is not strong at testing, but its record makes it able.
    expect(of(learningIds.gemini, 'testing')).toMatchObject({
      class: 'gemini',
      tasks: 6,
      firstPassPercent: 83,
      roundsTenths: 12,
      averageMinutes: 18,
      isCapable: true,
    });
    expect(of(learningIds.gemini, 'testing')?.isStrong).toBeUndefined();
    expect(of(learningIds.gemini, 'testing')?.capability).toBeGreaterThanOrEqual(600);
    // Codex has too few debugging tasks to count.
    expect(of('a1cx', 'debugging')).toMatchObject({ tasks: 2 });
    expect(of('a1cx', 'debugging')?.capability).toBeUndefined();
    expect(of('a1cx', 'algorithm')).toMatchObject({ isStrong: true, isCapable: true });
    // Counted, but not good enough yet.
    expect(of('a4gs', 'testing')?.capability).toBeLessThan(600);
    expect(of('a4gs', 'testing')?.isCapable).toBeUndefined();
    // Research on two classes, accounts first.
    expect(
      stats.filter((one) => 'account' in one.worker && one.worker.account === ids.research),
    ).toHaveLength(2);
    expect('account' in (stats[0]?.worker ?? {})).toBe(true);
  });

  it('lists only the team’s members when asked for one team, and refuses an unknown one', async () => {
    const { client } = setup();
    const work = await client.call('teams.outcomes', { team: teamIds.work });
    expect(work.some((one) => 'agent' in one.worker && one.worker.agent === 'a4gs')).toBe(false);
    expect((await client.call('teams.outcomes', {})).length).toBeGreaterThan(work.length);
    expect((await refusal(client.call('teams.outcomes', { team: 'gnone1' })))?.code).toBe(
      'not_found',
    );
  });

  it('credits the member a task was accepted from, once', async () => {
    const { client, teams } = setup();
    const before = await client.call('teams.outcomes', { team: teamIds.app });
    teams.changeJob(integrationIds.reviewed, { state: 'done' });
    // The event reaches the scheduler's listeners after the current task, as on the wire.
    await new Promise((resolve) => setTimeout(resolve, 0));
    const after = await client.call('teams.outcomes', { team: teamIds.app });
    const ui = (list: typeof before) =>
      list.find(
        (one) =>
          'account' in one.worker &&
          one.worker.account === ids.personal &&
          one.kind === 'ui_design',
      );
    expect(ui(before)).toBeUndefined();
    // Sent back once: two rounds, not the first time, its 26 minutes of work.
    expect(ui(after)).toMatchObject({
      tasks: 1,
      firstPassPercent: 0,
      roundsTenths: 20,
      averageMinutes: 26,
    });
    teams.changeJob(integrationIds.reviewed, { state: 'done', summary: 'again' });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(ui(await client.call('teams.outcomes', { team: teamIds.app }))?.tasks).toBe(1);
  });
});

describe('the mock’s budgets', () => {
  it('takes each budget in range, 0 for none, and refuses one past its limit', async () => {
    const { client } = setup();
    const set = (patch: { dailyRunHours?: number; goalMaxTasks?: number }) =>
      client.call('teams.setDispatchPolicy', { team: teamIds.app, ...patch });
    expect((await set({ dailyRunHours: 6, goalMaxTasks: 30 })).dispatch).toMatchObject({
      dailyRunHours: 6,
      goalMaxTasks: 30,
    });
    const cleared = await set({ dailyRunHours: 0 });
    expect(cleared.dispatch?.dailyRunHours).toBeUndefined();
    expect(cleared.dispatch?.goalMaxTasks).toBe(30);
    const hours = await refusal(set({ dailyRunHours: 1001 }));
    expect(hours?.params).toEqual({
      field: 'dailyRunHours',
      reason: 'out_of_range',
      limit: '1000',
    });
    const tasks = await refusal(set({ goalMaxTasks: 2001 }));
    expect(tasks?.params).toEqual({ field: 'goalMaxTasks', reason: 'out_of_range', limit: '2000' });
  });

  it('holds a team’s tasks once its hours are used, until midnight or a higher limit', async () => {
    const { client } = setup();
    const job = async () =>
      (await client.call('team.jobs', null)).find((one) => one.id === learningIds.deps);
    // Work used 8.5 of its 8 hours today.
    expect((await job())?.waiting).toMatchObject({ reason: 'budget_reached' });
    const until = Date.parse((await job())?.waiting?.until ?? '');
    expect(new Date(until).getHours()).toBe(0);
    expect(until).toBeGreaterThan(Date.now());
    await client.call('teams.setDispatchPolicy', { team: teamIds.work, dailyRunHours: 12 });
    expect((await job())?.waiting?.reason).not.toBe('budget_reached');
    await client.call('teams.setDispatchPolicy', { team: teamIds.work, dailyRunHours: 4 });
    expect((await job())?.waiting?.reason).toBe('budget_reached');
    await client.call('teams.setDispatchPolicy', { team: teamIds.work, dailyRunHours: 0 });
    expect((await job())?.waiting?.reason).not.toBe('budget_reached');
  });
});
