import { describe, expect, it } from 'vitest';
import { DaemonError } from '../../errors';
import type { ApiError, TeamMemberRef } from '../../types';
import { ids } from '../fixtures';
import { createMockConnection } from '../index';
import { latestMockTeams } from './index';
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

function mock() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const teams = latestMockTeams();
  if (!teams) throw new Error('the mock made no teams');
  teams.seedSampleJobs();
  const { client } = connection;
  const job = async (id: string) =>
    (await client.call('team.jobs', null)).find((one) => one.id === id);
  const hold = (worker: TeamMemberRef, isHeld: boolean) =>
    client.call('teams.holdWorker', { worker, isHeld });
  return { client, connection, teams, job, hold };
}

describe('the mock teams’ role tasks', () => {
  it('make a task wait for its role’s only member while it is paused, and go on after', async () => {
    const { connection, job, hold } = mock();
    expect((await job('trs02'))?.waiting).toEqual({ reason: 'workers_busy' });
    const view = await hold({ agent: 'a1cx' }, true);
    expect(view.state).toBe('held');
    expect(view.until).toBeUndefined();
    expect(view.problem).toBeUndefined();
    expect((await job('trs02'))?.waiting).toEqual({
      reason: 'worker_resting',
      rest: 'held',
      worker: { worker: { agent: 'a1cx' }, name: 'Codex' },
    });
    await hold({ agent: 'a1cx' }, false);
    expect((await job('trs02'))?.waiting).toEqual({ reason: 'workers_busy' });
    connection.dispose();
  });

  it('hand a paused member’s running task to the next member of its role', async () => {
    const { client, connection, job, hold } = mock();
    await hold({ account: ids.research }, true);
    expect(await job('tcd01')).toMatchObject({
      state: 'working',
      agent: 'a2cl',
      helperName: 'Claude Code（本機）',
      place: { role: 'coding', handovers: 2 },
    });
    expect((await job('tcd01'))?.helper).toBeUndefined();
    const feed = await client.call('teams.activity', { team: teamIds.app });
    expect(feed.entries.at(-1)).toMatchObject({
      job: 'tcd01',
      worker: { worker: { agent: 'a2cl' } },
      what: { kind: 'handedOver', from: { name: 'Research' }, cause: 'member_held' },
    });
    connection.dispose();
  });

  it('keep the role samples’ waits when the old queue looks again', async () => {
    const { client, connection, job } = mock();
    await client.call('team.setFactory', { instance: ids.work, running: false });
    expect((await job('trs02'))?.waiting).toEqual({ reason: 'workers_busy' });
    connection.dispose();
  });

  it('wait while their team’s factory is off', async () => {
    const { client, connection, job } = mock();
    const quota = (await job('tcd02'))?.waiting;
    await client.call('teams.update', { team: teamIds.app, factoryRunning: false });
    expect((await job('trs02'))?.waiting).toEqual({ reason: 'factory_paused' });
    expect((await job('tcd02'))?.waiting).toEqual({ reason: 'factory_paused' });
    expect((await job('tts02'))?.waiting?.reason).toBe('dependencies');
    await client.call('teams.update', { team: teamIds.app, factoryRunning: true });
    expect((await job('trs02'))?.waiting).toEqual({ reason: 'workers_busy' });
    expect((await job('tcd02'))?.waiting).toEqual(quota);
    connection.dispose();
  });

  it('go to a member named only while it can take them, saying why with the daemon’s reason', async () => {
    const { client, connection, hold } = mock();
    const reassign = (job: string, to: TeamMemberRef) =>
      refusal(client.call('team.reassign', { job, to }));
    const reasonOf = async (job: string, to: TeamMemberRef) =>
      (await reassign(job, to))?.params?.reason;
    await hold({ account: ids.research }, true);
    expect(await reassign('tcd02', { account: ids.research })).toMatchObject({
      code: 'invalid_request',
      message: 'Research is paused; let it work again first',
      params: { job: 'tcd02', reason: 'member_held' },
    });
    expect(await reasonOf('tcd02', { account: ids.clientA })).toBe('member_limited');
    expect(await reasonOf('tcd02', { agent: 'a1cx' })).toBe('not_in_role');
    expect(await reasonOf('tts02', { agent: 'a4gs' })).toBe('assignment_full');
    expect(await reasonOf('t9m4c', { account: ids.research })).toBe('not_a_team_task');
    expect(await reasonOf('tcd01', { agent: 'a2cl' })).toBe('task_running');
    expect(await reassign('tcd02', { agent: 'a2cl' })).toBeNull();
    // Back to the member it has: it goes on with it.
    expect(await reassign('tcd02', { agent: 'a2cl' })).toBeNull();
    // A task never given anyone goes to the member named.
    const taken = await client.call('team.reassign', { job: 'trs02', to: { agent: 'a1cx' } });
    expect(taken).toMatchObject({ agent: 'a1cx', helperName: 'Codex' });
    connection.dispose();
  });
});
