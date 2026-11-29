import { describe, expect, it } from 'vitest';
import { DaemonError } from '../../errors';
import type { ApiError } from '../../types';
import { ids } from '../fixtures';
import { createMockConnection } from '../index';
import { latestMockTeams } from './index';
import { goalIds, teamIds } from './samples';

async function refusal(promise: Promise<unknown>): Promise<ApiError | null> {
  try {
    await promise;
  } catch (error) {
    if (error instanceof DaemonError) return error.apiError;
    throw error;
  }
  return null;
}

/** Events reach the mock's own listeners after the current task, as on the wire. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

function mock() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const teams = latestMockTeams();
  if (!teams) throw new Error('the mock made no teams');
  const goal = async (id: string) =>
    (await connection.client.call('teams.goals', { team: teamIds.app })).find(
      (one) => one.id === id,
    );
  return { client: connection.client, connection, teams, goal };
}

describe('the mock teams’ goals', () => {
  it('refuses a folder that is not the team’s, and a team with no folder', async () => {
    const { client, connection } = mock();
    const elsewhere = client.call('teams.startGoal', {
      team: teamIds.app,
      text: '修好登入頁',
      folder: '/Users/me/Developer/other',
    });
    expect(await refusal(elsewhere)).toMatchObject({
      code: 'invalid_request',
      params: { reason: 'not_a_team_folder' },
    });
    const empty = await client.call('teams.create', {
      name: 'Empty',
      folders: [],
      withPresets: false,
    });
    expect(
      await refusal(client.call('teams.startGoal', { team: empty.id, text: '修好登入頁' })),
    ).toMatchObject({ code: 'invalid_request', params: { reason: 'no_folder' } });
    connection.dispose();
  });

  it('waits for a lead while the server pauses the chat engine, then goes on where it was', async () => {
    const { client, connection, teams, goal } = mock();
    const before = await goal(goalIds.scroll);
    teams.pauseEngine(true);
    const paused = await goal(goalIds.scroll);
    expect(paused).toMatchObject({
      state: 'waiting_lead',
      lead: { name: 'Personal' },
      waiting: { cause: 'engine_paused' },
    });
    expect(paused?.chat).toBeUndefined();
    expect(paused?.waiting?.worker).toBeUndefined();
    expect(paused?.waiting?.until).toBeUndefined();
    expect(paused?.waiting?.reason).toMatch(
      /^the server paused the daemon's chat engine for now: /,
    );
    const started = await client.call('teams.startGoal', { team: teamIds.app, text: '修好登入頁' });
    expect(started).toMatchObject({ state: 'waiting_lead', waiting: { cause: 'engine_paused' } });
    expect(started.lead).toBeUndefined();
    expect((await client.call('teams.openGoal', { goal: started.id })).state).toBe('waiting_lead');

    teams.pauseEngine(false);
    expect(await goal(goalIds.scroll)).toMatchObject({
      state: 'running',
      session: before?.session,
      chat: { instance: ids.personal, session: before?.session },
    });
    const idle = await goal(goalIds.signing);
    expect(idle?.state).toBe('idle');
    expect(idle?.waiting).toBeUndefined();
    const now = await goal(started.id);
    expect(now).toMatchObject({ state: 'starting', chat: { instance: ids.personal } });
    expect(now?.chat?.session).toBe(now?.session);
    connection.dispose();
  });

  it('waits when the goal’s folder cannot be shared with its lead', async () => {
    const { connection, teams } = mock();
    const waiting = teams.refuseGoalFolder(goalIds.roles);
    expect(waiting).toMatchObject({
      state: 'waiting_lead',
      lead: { name: 'Personal' },
      waiting: {
        worker: { worker: { account: ids.personal }, name: 'Personal' },
        cause: 'folder_not_shared',
      },
    });
    expect(waiting.chat).toBeUndefined();
    expect(waiting.waiting?.until).toBeUndefined();
    expect(waiting.waiting?.reason).toMatch(/^the goal's folder could not be shared: /);
    connection.dispose();
  });

  it('moves a goal off a paused lead, and waits for one when every lead is paused', async () => {
    const { client, connection, goal } = mock();
    const hold = (account: string, isHeld: boolean) =>
      client.call('teams.holdWorker', { worker: { account }, isHeld });
    await hold(ids.personal, true);
    const moved = await goal(goalIds.scroll);
    expect(moved).toMatchObject({
      state: 'running',
      lead: { name: 'Research' },
      chat: { instance: ids.research, session: moved?.session },
    });
    expect(moved?.leadChanges?.at(-1)).toMatchObject({
      from: { name: 'Personal' },
      to: { name: 'Research' },
      cause: 'member_held',
    });
    await hold(ids.research, true);
    const waiting = await goal(goalIds.scroll);
    expect(waiting).toMatchObject({
      state: 'waiting_lead',
      lead: { name: 'Research' },
      waiting: {
        worker: { worker: { account: ids.personal }, name: 'Personal' },
        reason: 'no lead member can take it now; Personal is paused',
      },
    });
    expect(waiting?.waiting?.until).toBeUndefined();
    expect(waiting?.waiting?.cause).toBeUndefined();
    await hold(ids.personal, false);
    expect(await goal(goalIds.scroll)).toMatchObject({
      state: 'running',
      lead: { name: 'Personal' },
      chat: { instance: ids.personal },
    });
    connection.dispose();
  });

  it('waits for a lead whose Claude Code sign-in ended', async () => {
    const { client, connection, goal } = mock();
    await client.call('teams.setMembers', {
      team: teamIds.app,
      role: 'lead',
      members: [{ worker: { account: ids.personal }, concurrency: 2 }],
    });
    connection.scenarios.signInEnded(2, true);
    await settle();
    expect(await goal(goalIds.roles)).toMatchObject({
      state: 'waiting_lead',
      lead: { name: 'Personal' },
      waiting: {
        worker: { name: 'Personal' },
        reason: 'no lead member can take it now; Personal is signed out of Claude Code',
      },
    });
    connection.scenarios.signInEnded(2, false);
    await settle();
    expect((await goal(goalIds.roles))?.state).toBe('running');
    connection.dispose();
  });

  it('ends the conversation of an archived goal and keeps its lead; it does not open', async () => {
    const { client, connection } = mock();
    const archived = await client.call('teams.updateGoal', {
      goal: goalIds.scroll,
      isArchived: true,
    });
    expect(archived).toMatchObject({ state: 'idle', isArchived: true, lead: { name: 'Personal' } });
    expect(archived.chat).toBeUndefined();
    expect(await client.call('teams.openGoal', { goal: goalIds.scroll })).toEqual(archived);
    connection.dispose();
  });

  it('opens an idle goal on the lead that ran it last, in the same session', async () => {
    const { client, connection } = mock();
    const opened = await client.call('teams.openGoal', { goal: goalIds.release });
    expect(opened).toMatchObject({
      state: 'running',
      lead: { name: 'Research' },
      chat: { instance: ids.research, session: opened.session },
    });
    expect(opened.leadChanges).toBeUndefined();
    connection.dispose();
  });
});
