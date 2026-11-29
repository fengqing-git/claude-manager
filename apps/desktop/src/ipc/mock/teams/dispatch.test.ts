import { describe, expect, it } from 'vitest';
import { DaemonError } from '../../errors';
import type { ApiError, DaemonEvent, TeamJob } from '../../types';
import { ids } from '../fixtures';
import { createMockConnection } from '../index';
import { dispatchIds } from './dispatchSamples';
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

function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const events: DaemonEvent[] = [];
  connection.client.subscribe((event) => events.push(event));
  return { ...connection, events };
}

const FOLDER = '/Users/me/Developer/claude-manager';

describe('the mock’s dispatch', () => {
  it('lists every account, then every agent, with the person’s own settings', async () => {
    const { client, events, dispose } = setup();
    const profiles = await client.call('teams.profiles', null);
    const kinds = profiles.map((one) => ('account' in one.worker ? 'account' : 'agent'));
    expect(kinds.indexOf('agent')).toBeGreaterThan(kinds.lastIndexOf('account'));
    const research = profiles.find(
      (one) => 'account' in one.worker && one.worker.account === ids.research,
    );
    expect(research).toMatchObject({
      class: 'claude_opus',
      strengths: ['performance', 'systems', 'backend'],
      custom: { strengths: ['performance', 'systems', 'backend'] },
    });
    const reset = await client.call('teams.setProfile', { worker: { account: ids.research } });
    expect(reset.custom).toBeUndefined();
    expect(reset.strengths).toEqual([
      'architecture',
      'ui_design',
      'frontend',
      'review',
      'debugging',
    ]);
    expect(events.some((event) => event.event === 'teams.profiles')).toBe(true);
    const twice = await refusal(
      client.call('teams.setProfile', {
        worker: { agent: 'a1cx' },
        strengths: ['algorithm', 'algorithm'],
      }),
    );
    expect(twice?.params).toMatchObject({ reason: 'repeated' });
    dispose();
  });

  it('routes a task by its kind: the covering role, or a member borrowed for its engine', async () => {
    const { client, dispose } = setup();
    const [algorithm, borrowed] = await client.call('teams.createTasks', {
      team: teamIds.app,
      goal: goalIds.scroll,
      folder: FOLDER,
      tasks: [
        { title: '排序', task: '…', work: { kind: 'algorithm' } },
        { title: '佇列', task: '…', work: { kind: 'algorithm', engine: 'codex' } },
      ],
    });
    expect(algorithm?.place).toMatchObject({
      role: 'coding',
      placement: { step: 'role', role: 'coding', kind: 'algorithm' },
    });
    expect(borrowed?.place).toMatchObject({
      role: 'research',
      placement: { step: 'borrowed', worker: { worker: { agent: 'a1cx' }, name: 'Codex' } },
    });
    const kindless = await refusal(
      client.call('teams.createTasks', {
        team: teamIds.app,
        folder: FOLDER,
        tasks: [{ title: '沒有種類', task: '…' }],
      }),
    );
    expect(kindless?.code).toBe('invalid_request');
    dispose();
  });

  it('asks the person with a card when nobody can take a task, and goes on once applied', async () => {
    const { client, events, dispose } = setup();
    const [made] = await client.call('teams.createTasks', {
      team: teamIds.app,
      goal: goalIds.scroll,
      folder: FOLDER,
      tasks: [{ title: '權限檢查', task: '…', role: 'r7sec1' }],
    });
    expect(made?.waiting).toEqual({ reason: 'needs_owner' });
    expect(made?.place?.placement).toMatchObject({ step: 'needs_owner', fromRole: 'r7sec1' });
    const [card] = await client.call('teams.suggestions', { team: teamIds.app });
    expect(card).toMatchObject({
      goal: goalIds.scroll,
      jobs: [made?.id],
      state: 'open',
      action: { type: 'addMember', role: 'r7sec1' },
    });
    const applied = await client.call('teams.actOnSuggestion', {
      suggestion: card?.id ?? '',
      apply: true,
    });
    expect(applied.state).toBe('applied');
    const team = (await client.call('teams.list', null)).find((one) => one.id === teamIds.app);
    expect(team?.roles.find((role) => role.id === 'r7sec1')?.members).toHaveLength(1);
    const job = (await client.call('team.jobs', null)).find((one) => one.id === made?.id);
    expect(job?.place?.placement?.step).toBe('named');
    expect(events.filter((event) => event.event === 'teams.suggestion').length).toBeGreaterThan(1);
    const again = await refusal(
      client.call('teams.actOnSuggestion', { suggestion: card?.id ?? '', apply: false }),
    );
    expect(again?.code).toBe('conflict');
    dispose();
  });

  it('puts a card aside, the task still waiting, and folds a later task into it', async () => {
    const { client, dispose } = setup();
    const make = () =>
      client.call('teams.createTasks', {
        team: teamIds.app,
        goal: goalIds.scroll,
        folder: FOLDER,
        tasks: [{ title: '權限檢查', task: '…', role: 'r7sec1' }],
      });
    const [first] = await make();
    const [card] = await client.call('teams.suggestions', { team: teamIds.app });
    await client.call('teams.actOnSuggestion', { suggestion: card?.id ?? '', apply: false });
    const [second] = await make();
    const cards = await client.call('teams.suggestions', { team: teamIds.app });
    expect(cards).toHaveLength(1);
    expect(cards[0]).toMatchObject({ state: 'dismissed', jobs: [first?.id, second?.id] });
    dispose();
  });

  it('moves, pins and lets go of a waiting task as the person says', async () => {
    const { client, dispose } = setup();
    const [made] = await client.call('teams.createTasks', {
      team: teamIds.app,
      folder: FOLDER,
      tasks: [{ title: '排序', task: '…', work: { kind: 'algorithm' } }],
    });
    const job = made?.id ?? '';
    expect((await refusal(client.call('teams.placeTask', { job, pin: true })))?.params).toEqual({
      reason: 'pin_without_worker',
    });
    const moved: TeamJob = await client.call('teams.placeTask', {
      job,
      role: 'testing',
      pin: false,
    });
    expect(moved.place).toMatchObject({ role: 'testing', placement: { step: 'owner' } });
    const outsider = await refusal(
      client.call('teams.placeTask', { job, worker: { account: ids.work }, pin: true }),
    );
    expect(outsider?.params).toEqual({ reason: 'not_in_role' });
    const pinned = await client.call('teams.placeTask', {
      job,
      worker: { agent: 'a4gs' },
      pin: true,
    });
    expect(pinned.place?.placement).toMatchObject({
      step: 'owner',
      isPinned: true,
      worker: { name: 'Goose' },
    });
    const released = await client.call('teams.placeTask', { job, pin: false });
    expect(released.place?.placement).toMatchObject({ step: 'role', role: 'coding' });
    latestMockTeams()?.seedSampleJobs();
    const running = await refusal(client.call('teams.placeTask', { job: 'tcd01', pin: false }));
    expect(running?.params).toEqual({ reason: 'task_running' });
    dispose();
  });

  it('sets a role’s kinds and a team’s policy, refusing what the daemon refuses', async () => {
    const { client, dispose } = setup();
    const team = teamIds.app;
    expect(
      (await refusal(client.call('teams.setRoleKinds', { team, role: 'lead', kinds: [] })))?.params,
    ).toMatchObject({ reason: 'lead_role' });
    expect(
      (
        await refusal(
          client.call('teams.setRoleKinds', { team, role: 'coding', kinds: ['docs', 'docs'] }),
        )
      )?.params,
    ).toMatchObject({ reason: 'repeated' });
    const own = await client.call('teams.setRoleKinds', { team, role: 'coding', kinds: ['docs'] });
    expect(own.roles.find((role) => role.id === 'coding')).toMatchObject({
      kinds: ['docs'],
      hasOwnKinds: true,
    });
    const back = await client.call('teams.setRoleKinds', { team, role: 'coding' });
    const coding = back.roles.find((role) => role.id === 'coding');
    expect(coding?.hasOwnKinds).toBeUndefined();
    expect(coding?.kinds?.[0]).toBe('algorithm');
    const capped = await client.call('teams.setDispatchPolicy', {
      team,
      maxRunning: 3,
      cost: 'saving',
    });
    expect(capped.dispatch).toMatchObject({ maxRunning: 3, cost: 'saving', allowBorrowing: true });
    const free = await client.call('teams.setDispatchPolicy', { team, maxRunning: 0 });
    expect(free.dispatch?.maxRunning).toBeUndefined();
    expect(
      (await refusal(client.call('teams.setDispatchPolicy', { team, leadMaxMinutes: 61 })))?.code,
    ).toBe('invalid_request');
    dispose();
  });

  it('estimates an agent’s usage from its recent limits, an account’s from its reading', async () => {
    const { client, dispose } = setup();
    const workers = await client.call('teams.workers', null);
    const codex = workers.find((one) => 'agent' in one.worker && one.worker.agent === 'a1cx');
    expect(codex?.quota).toMatchObject({ basis: 'recent_limits', limitsThisWeek: 2 });
    const personal = workers.find(
      (one) => 'account' in one.worker && one.worker.account === ids.personal,
    );
    expect(personal?.quota).toMatchObject({ basis: 'reading', leftPercent: 52 });
    dispose();
  });

  it('shows the preview’s samples: a borrowed task, a card, and a task parked on a missing role', async () => {
    const { client, dispose } = setup();
    latestMockTeams()?.seedDispatchSamples();
    const jobs = await client.call('team.jobs', null);
    expect(jobs.find((one) => one.id === dispatchIds.borrowed)?.place?.placement?.step).toBe(
      'borrowed',
    );
    const parked = jobs.find((one) => one.id === dispatchIds.parked);
    const clientA = (await client.call('teams.list', null)).find(
      (one) => one.id === teamIds.clientA,
    );
    expect(clientA?.roles.some((role) => role.id === parked?.place?.role)).toBe(false);
    const cards = await client.call('teams.suggestions', { team: teamIds.app });
    expect(cards.map((card) => card.state).sort()).toEqual(['applied', 'open']);
    dispose();
  });

  it('refuses to hand a task to a member who cannot take it now, or of another AI', async () => {
    const { client, dispose } = setup();
    latestMockTeams()?.seedDispatchSamples();
    // Codex runs its one task of 調研 now.
    const busy = await refusal(
      client.call('teams.placeTask', {
        job: 'tdsp5',
        role: 'research',
        worker: { agent: 'a1cx' },
        pin: false,
      }),
    );
    expect(busy?.params).toMatchObject({ reason: 'assignment_full' });
    // Pinning only says who: it waits for Codex.
    const pinned = await client.call('teams.placeTask', {
      job: 'tdsp5',
      role: 'research',
      worker: { agent: 'a1cx' },
      pin: true,
    });
    expect(pinned.place?.placement).toMatchObject({ step: 'owner', isPinned: true });
    const [codexOnly] = await client.call('teams.createTasks', {
      team: teamIds.app,
      folder: FOLDER,
      tasks: [{ title: '佇列', task: '…', work: { kind: 'algorithm', engine: 'codex' } }],
    });
    const other = await refusal(
      client.call('teams.placeTask', {
        job: codexOnly?.id ?? '',
        role: 'testing',
        worker: { agent: 'a4gs' },
        pin: true,
      }),
    );
    expect(other?.params).toMatchObject({ reason: 'engine_mismatch' });
    dispose();
  });

  it('leaves a task without a kind in its role when it goes back to automatic', async () => {
    const { client, dispose } = setup();
    const [made] = await client.call('teams.createTasks', {
      team: teamIds.app,
      folder: FOLDER,
      tasks: [{ title: '補文件', task: '…', role: 'research' }],
    });
    const job = made?.id ?? '';
    await client.call('teams.placeTask', { job, role: 'testing', pin: false });
    const back = await client.call('teams.placeTask', { job, pin: false });
    expect(back.place?.role).toBe('testing');
    expect(back.place?.placement).toMatchObject({ step: 'named', role: 'testing' });
    expect(back.place?.placement?.fromRole).toBeUndefined();
    dispose();
  });

  it('says a card was decided already, and an applied card’s task names no role it left', async () => {
    const { client, events, dispose } = setup();
    latestMockTeams()?.seedDispatchSamples();
    const decided = await refusal(
      client.call('teams.actOnSuggestion', { suggestion: dispatchIds.oldCard, apply: true }),
    );
    expect(decided).toMatchObject({ code: 'conflict', params: { reason: 'decided' } });
    // Applied, the card's task starts where it waited: its line names no role it left.
    await client.call('teams.actOnSuggestion', { suggestion: dispatchIds.card, apply: true });
    const line = events
      .flatMap((event) => (event.event === 'teams.activity' ? event.data.entries : []))
      .find((entry) => entry.what.kind === 'rerouted' && entry.job === dispatchIds.security);
    expect(line?.role).toBe('r7sec1');
    expect(line?.what).not.toHaveProperty('from');
    dispose();
  });
});
