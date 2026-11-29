import { afterEach, describe, expect, it } from 'vitest';
import { DaemonError } from '../../errors';
import type { ApiError, DaemonEvent, TeamIntegration } from '../../types';
import { HOME } from '../fixtures';
import { createMockConnection } from '../index';
import { latestMockTeams, type MockTeams } from './index';
import { integrationIds } from './integrationSamples';
import { goalIds, teamIds } from './samples';

const FOLDER = `${HOME}/Developer/claude-manager`;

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
});

/** The quiet mock with the board's tasks and phase 2's samples. */
function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  dispose = connection.dispose;
  const teams = latestMockTeams() as MockTeams;
  teams.seedSampleJobs();
  teams.seedIntegrationSamples();
  const events: DaemonEvent[] = [];
  connection.client.subscribe((event) => events.push(event));
  return { ...connection, teams, events };
}

const land = (client: ReturnType<typeof setup>['client'], goal: string) =>
  client.call('teams.landGoal', { goal, repository: FOLDER });

describe('the mock’s integration branches', () => {
  it('lists the team’s branches oldest first, and refuses a team that is not there', async () => {
    const { client } = setup();
    const list = await client.call('teams.integrations', { team: teamIds.app });
    expect(list.map((one) => [one.goal, one.state])).toEqual([
      [goalIds.release, 'passed'],
      [goalIds.signing, 'failed'],
      [integrationIds.goal, 'conflict'],
    ]);
    expect(await client.call('teams.integrations', { team: teamIds.clientA })).toEqual([]);
    expect((await refusal(client.call('teams.integrations', { team: 'gnone1' })))?.code).toBe(
      'not_found',
    );
  });

  it('keeps each sample task’s merge on the task, as the board reads it', async () => {
    const { client } = setup();
    const jobs = await client.call('team.jobs', null);
    const byId = (id: string) => jobs.find((job) => job.id === id);
    expect(byId(integrationIds.conflicted)?.place?.merge).toMatchObject({
      state: 'conflict',
      integrationJob: integrationIds.integrating,
    });
    expect(byId(integrationIds.released)?.place?.merge?.state).toBe('merged');
    expect(byId(integrationIds.integrating)?.place?.integrates?.job).toBe(
      integrationIds.conflicted,
    );
    expect(byId(integrationIds.locked)?.waiting).toEqual({
      reason: 'area_locked',
      jobs: [integrationIds.escalated],
    });
  });

  it('refuses to land for each reason the daemon gives, leaving the branch as it was', async () => {
    const { client, teams } = setup();
    const mock = teams.integrationMock();
    const reasonOf = async (goal: string) => (await refusal(land(client, goal)))?.params;

    expect(await refusal(land(client, 'release'))).toMatchObject({
      code: 'invalid_request',
      params: { field: 'goal' },
    });
    expect((await refusal(land(client, 'o9none')))?.code).toBe('not_found');

    const branch = () => mock.find(goalIds.release, FOLDER) as TeamIntegration;
    mock.put({ ...branch(), state: 'merging' });
    expect(await reasonOf(goalIds.release)).toMatchObject({ reason: 'busy' });
    mock.put({ ...branch(), state: 'passed' });

    mock.setFolder(FOLDER, { branch: 'feature/x' });
    expect(await reasonOf(goalIds.release)).toEqual({
      reason: 'branch_changed',
      branch: 'feature/x',
    });
    mock.setFolder(FOLDER, { branch: 'main', dirty: ['src/a.ts', 'src/b.ts'] });
    expect(await reasonOf(goalIds.release)).toEqual({
      reason: 'dirty',
      files: 'src/a.ts\nsrc/b.ts',
    });
    mock.setFolder(FOLDER, { dirty: [], conflict: ['Cargo.lock'] });
    expect(await reasonOf(goalIds.release)).toEqual({ reason: 'conflict', files: 'Cargo.lock' });
    mock.setFolder(FOLDER, { conflict: [] });

    const { workBranch: _, ...offBranch } = branch();
    mock.put(offBranch);
    expect(await reasonOf(goalIds.release)).toMatchObject({ reason: 'no_work_branch' });
    mock.put({ ...branch(), workBranch: 'main', problem: 'no_git_account' });
    expect(await reasonOf(goalIds.release)).toMatchObject({ reason: 'no_git_account' });
    const { problem: __, ...settled } = branch();
    mock.put(settled);

    expect(mock.find(goalIds.release, FOLDER)?.state).toBe('passed');
  });

  it('lands a branch once: fast-forward, told to every client, then nothing to land', async () => {
    const { client, events } = setup();
    const landed = await land(client, goalIds.release);
    expect(landed.state).toBe('landed');
    expect(landed.landed).toMatchObject({ into: 'main', isFastForward: true });
    expect(landed.worktree).toBeUndefined();
    expect(events).toContainEqual(
      expect.objectContaining({
        event: 'teams.integration',
        data: expect.objectContaining({ goal: goalIds.release, state: 'landed' }),
      }),
    );
    const feed = await client.call('teams.activity', { team: teamIds.app });
    expect(feed.entries.at(-1)?.what).toEqual({ kind: 'landed', into: 'main' });
    expect((await refusal(land(client, goalIds.release)))?.params?.reason).toBe('nothing_to_land');
  });

  it('makes a merge commit when the work branch moved on', async () => {
    const { client, teams } = setup();
    teams.integrationMock().setFolder(FOLDER, { hasDiverged: true });
    const before = teams.integrationMock().find(goalIds.signing, FOLDER);
    const landed = await land(client, goalIds.signing);
    expect(landed.landed?.isFastForward).toBeUndefined();
    // The merge commit goes on the integration branch too, past what was landed.
    expect(landed.landed?.commit).toBe(before?.head);
    expect(landed.head).not.toBe(before?.head);
    expect(landed.synced).toBe(landed.head);
    expect((await refusal(land(client, goalIds.signing)))?.params?.reason).toBe('nothing_to_land');
  });

  it('refuses to retry a merge while the branch merges or checks', async () => {
    const { client, teams } = setup();
    const branch = teams.integrationMock().find(integrationIds.goal, FOLDER);
    if (branch) teams.integrationMock().put({ ...branch, state: 'checking' });
    const busy = await refusal(client.call('teams.retryMerge', { job: integrationIds.conflicted }));
    expect([busy?.code, busy?.params?.reason]).toEqual(['invalid_request', 'busy']);
  });

  it('puts a stopped merge back in its place, cancelling its open integration task', async () => {
    const { client, teams } = setup();
    expect(
      (await refusal(client.call('teams.retryMerge', { job: integrationIds.stored })))?.params
        ?.reason,
    ).toBe('not_retryable');
    expect((await refusal(client.call('teams.retryMerge', { job: 'tnone' })))?.code).toBe(
      'not_found',
    );

    const before = teams.integrationMock().find(integrationIds.goal, FOLDER);
    const queuedAt = before?.items.find((item) => item.job === integrationIds.conflicted)?.queuedAt;
    const job = await client.call('teams.retryMerge', { job: integrationIds.conflicted });
    expect(job.place?.merge).toMatchObject({ state: 'queued', queuedAt });
    expect(job.place?.merge?.rounds).toBeUndefined();

    const jobs = await client.call('team.jobs', null);
    expect(jobs.find((one) => one.id === integrationIds.integrating)?.state).toBe('cancelled');
    const after = teams.integrationMock().find(integrationIds.goal, FOLDER);
    expect(after?.state).toBe('merging');
    expect(after?.items.map((item) => item.job)).toEqual([
      integrationIds.stored,
      integrationIds.conflicted,
    ]);
  });

  it('merges what the integration task resolved, and the branch goes on', async () => {
    const { teams, client } = setup();
    const mock = teams.integrationMock();
    mock.resolve(integrationIds.integrating);
    const merging = mock.find(integrationIds.goal, FOLDER);
    expect(merging?.state).toBe('merging');
    await new Promise((resolve) => setTimeout(resolve, 1700));
    const done = mock.find(integrationIds.goal, FOLDER);
    expect(done?.state).toBe('idle');
    expect(done?.items.find((item) => item.job === integrationIds.conflicted)?.state).toBe(
      'merged',
    );
    const jobs = await client.call('team.jobs', null);
    const original = jobs.find((one) => one.id === integrationIds.conflicted);
    expect(original?.place?.merge?.state).toBe('merged');
    expect(original?.noteKind).toBeUndefined();
    expect(jobs.find((one) => one.id === integrationIds.integrating)?.state).toBe('done');
  });

  it('keeps the samples’ history: reviews with findings, an escalation, Claude Manager’s tasks', async () => {
    const { client } = setup();
    const reviewed = await client.call('team.history', { job: integrationIds.reviewed });
    const review = reviewed.entries.find((entry) => entry.kind === 'cross_review');
    expect(review).toMatchObject({ outcome: 'changes', round: 1 });
    expect(review?.kind === 'cross_review' && review.findings?.length).toBe(3);
    const integrating = await client.call('team.history', { job: integrationIds.integrating });
    expect(integrating.entries[0]).toMatchObject({ kind: 'created', by: 'check' });
  });
});
