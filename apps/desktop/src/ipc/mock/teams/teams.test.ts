import { describe, expect, it } from 'vitest';
import { DaemonError } from '../../errors';
import type { ApiError, DaemonEvent } from '../../types';
import { ids } from '../fixtures';
import { createMockConnection } from '../index';
import { latestMockTeams } from './index';
import { goalIds, teamIds } from './samples';

async function failure(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    return error instanceof DaemonError ? error.apiError.code : 'other';
  }
  return 'none';
}

async function refusal(promise: Promise<unknown>): Promise<ApiError | null> {
  try {
    await promise;
  } catch (error) {
    if (error instanceof DaemonError) return error.apiError;
    throw error;
  }
  return null;
}

describe('the mock role-based teams', () => {
  it('lists the teams with 監工 first and the old 協作 settings as teams', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const teams = await client.call('teams.list', null);
    expect(teams.map((team) => team.id)).toEqual([teamIds.app, teamIds.work, teamIds.clientA]);
    for (const team of teams) expect(team.roles[0]?.id).toBe('lead');
    const work = teams.find((team) => team.id === teamIds.work);
    expect(work?.name).toBeUndefined();
    expect(work?.fromAccount).toBe(ids.work);
    expect(work?.roles.find((role) => role.id === 'lead')?.members[0]?.worker).toEqual({
      account: ids.work,
    });
    dispose();
  });

  it('keeps a concurrency for each role an account is in', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    await client.call('teams.setMembers', {
      team: teamIds.app,
      role: 'operations',
      members: [{ worker: { account: ids.work }, concurrency: 1 }],
    });
    const workers = await client.call('teams.workers', null);
    const work = workers.find(
      (worker) => 'account' in worker.worker && worker.worker.account === ids.work,
    );
    const inApp = work?.assignments.filter((assignment) => assignment.team === teamIds.app);
    expect(inApp).toEqual([
      expect.objectContaining({ role: 'coding', concurrency: 3 }),
      expect.objectContaining({ role: 'operations', concurrency: 1 }),
    ]);
    const twice = client.call('teams.setMembers', {
      team: teamIds.app,
      role: 'operations',
      members: [
        { worker: { account: ids.work }, concurrency: 1 },
        { worker: { account: ids.work }, concurrency: 2 },
      ],
    });
    expect(await failure(twice)).toBe('invalid_request');
    dispose();
  });

  it('keeps each assignment’s own model and effort, checked against what its member offers', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const set = (members: unknown[]) =>
      client.call('teams.setMembers', {
        team: teamIds.app,
        role: 'research',
        members: members as never,
      });
    const changed = await set([
      { worker: { account: ids.work }, concurrency: 1, model: 'opus', effort: 'max' },
      { worker: { agent: 'a1cx' }, concurrency: 1, model: 'gpt-5.5', effort: 'minimal' },
      { worker: { account: ids.personal }, concurrency: 1, model: '', effort: '' },
    ]);
    const research = changed.roles.find((role) => role.id === 'research');
    expect(research?.members.map(({ model, effort }) => ({ model, effort }))).toEqual([
      { model: 'opus', effort: 'max' },
      { model: 'gpt-5.5', effort: 'minimal' },
      { model: undefined, effort: undefined },
    ]);
    const listed = await client.call('teams.list', null);
    expect(listed.find((team) => team.id === teamIds.app)?.roles).toContainEqual(research);
    for (const [member, field, reason] of [
      [
        { worker: { account: ids.work }, concurrency: 1, model: 'gpt-5.5' },
        'model',
        'unknown_model',
      ],
      [
        { worker: { account: ids.work }, concurrency: 1, effort: 'ultra' },
        'effort',
        'unknown_effort',
      ],
      [{ worker: { agent: 'a1cx' }, concurrency: 1, model: 'opus' }, 'model', 'unknown_model'],
      [
        { worker: { agent: 'a1cx' }, concurrency: 1, model: 'gpt-5.5-codex', effort: 'minimal' },
        'effort',
        'unknown_effort',
      ],
      [{ worker: { agent: 'a4gs' }, concurrency: 1, model: 'x' }, 'model', 'no_choices'],
      [{ worker: { agent: 'a2cl' }, concurrency: 1, model: 'opus' }, 'model', 'choices_unknown'],
    ] as const) {
      const refused = await refusal(set([member]));
      expect(refused?.code).toBe('invalid_request');
      expect(refused?.params).toMatchObject({ field, reason });
    }
    dispose();
  });

  it('refuses to remove 監工, a stale memory edit and a line that looks like a secret', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    expect(
      await failure(client.call('teams.removeRole', { team: teamIds.app, role: 'lead' })),
    ).toBe('invalid_request');
    const memory = await client.call('teams.memory', { team: teamIds.app });
    const stale = client.call('teams.setMemory', {
      team: teamIds.app,
      text: 'x',
      revision: memory.revision - 1,
    });
    expect(await failure(stale)).toBe('conflict');
    const secret = client.call('teams.setMemory', {
      team: teamIds.app,
      text: 'deploy with\npassword: hunter2',
      revision: memory.revision,
    });
    expect(await failure(secret)).toBe('invalid_request');
    const saved = await client.call('teams.setMemory', {
      team: teamIds.app,
      text: '## 慣例',
      revision: memory.revision,
    });
    expect(saved).toMatchObject({ revision: memory.revision + 1, updatedBy: 'user' });
    dispose();
  });

  it('hands a task to a role and refuses one without a role', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const base = {
      team: teamIds.app,
      goal: goalIds.roles,
      folder: '/Users/me/Developer/claude-manager',
    };
    const [made] = await client.call('teams.createTasks', {
      ...base,
      tasks: [{ title: '跑整合測試', task: '跑 cargo test', role: 'testing' }],
    });
    expect(made?.place).toEqual({
      team: teamIds.app,
      role: 'testing',
      goal: goalIds.roles,
      placement: { step: 'named', role: 'testing', at: expect.any(String) },
    });
    const jobs = await client.call('team.jobs', null);
    expect(jobs.some((job) => job.id === made?.id)).toBe(true);
    const unroled = client.call('teams.createTasks', {
      ...base,
      tasks: [{ title: '沒有角色', task: '…' }],
    });
    expect(await failure(unroled)).toBe('invalid_request');
    dispose();
  });

  it('starts a goal on the first 監工 member and says where to watch it', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const goal = await client.call('teams.startGoal', { team: teamIds.app, text: '修好登入頁' });
    expect(goal).toMatchObject({ title: '修好登入頁', state: 'starting' });
    expect(goal.chat?.instance).toBe(ids.personal);
    expect(goal.chat?.session).toBe(goal.session);
    const goals = await client.call('teams.goals', { team: teamIds.app });
    expect(goals[0]?.id).toBe(goal.id);
    dispose();
  });

  it('refuses with the daemon’s codes and reasons', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    latestMockTeams()?.seedSampleJobs();
    const team = teamIds.app;
    const move = (role: string, before?: string) =>
      refusal(client.call('teams.moveRole', { team, role, before }));
    expect(await move('lead')).toMatchObject({ params: { reason: 'lead_role' } });
    expect(await move('coding', 'lead')).toMatchObject({ params: { reason: 'lead_role' } });
    expect((await move('coding', 'rzzzzz'))?.code).toBe('not_found');
    const order = (await client.call('teams.list', null))[0]?.roles.map((role) => role.id);
    expect(await move('coding', 'coding')).toBeNull();
    expect((await client.call('teams.list', null))[0]?.roles.map((role) => role.id)).toEqual(order);
    const added = client.call('teams.addRole', {
      team,
      name: '資料庫',
      duty: '管資料庫遷移。',
      avatar: { kind: 'text', text: '資', color: 'teal' },
      rules: {},
      before: 'lead',
    });
    expect(await refusal(added)).toMatchObject({ params: { reason: 'lead_role' } });
    const members = (role: string, list: { worker: { account: string } | { agent: string } }[]) =>
      refusal(
        client.call('teams.setMembers', {
          team,
          role,
          members: list.map((one) => ({ ...one, concurrency: 1 })),
        }),
      );
    expect(await members('lead', [{ worker: { agent: 'a1cx' } }])).toMatchObject({
      params: { reason: 'agent_lead' },
    });
    expect(
      await members('coding', [{ worker: { agent: 'a1cx' } }, { worker: { agent: 'a1cx' } }]),
    ).toMatchObject({ params: { reason: 'duplicate_member', worker: 'agent:a1cx' } });
    const many = Array.from({ length: 33 }, (_, index) => ({ worker: { agent: `a${index}x` } }));
    expect(await members('coding', many)).toMatchObject({
      params: { reason: 'too_many_members', limit: '32' },
    });
    expect(await refusal(client.call('teams.removeRole', { team, role: 'coding' }))).toMatchObject({
      code: 'invalid_request',
      params: { reason: 'role_in_use', tasks: '3' },
    });
    const huge = client.call('teams.setRoleImage', {
      team,
      role: 'coding',
      image: 'A'.repeat(14_000_000),
    });
    expect(await refusal(huge)).toMatchObject({ code: 'avatar_invalid' });
    dispose();
  });

  it('answers no picture once a role’s picture gave way to an icon', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const team = teamIds.app;
    await client.call('teams.setRoleImage', { team, role: 'testing', image: 'iVBORw0KGgo=' });
    expect(await client.call('teams.roleImage', { team, role: 'testing' })).not.toBeNull();
    await client.call('teams.updateRole', {
      team,
      role: 'testing',
      avatar: { kind: 'icon', icon: 'test', color: 'green' },
      rules: {},
    });
    expect(await client.call('teams.roleImage', { team, role: 'testing' })).toBeNull();
    dispose();
  });

  it('pages the feed by one line at least, and names the 監工 behind a dispatch', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const page = await client.call('teams.activity', { team: teamIds.app, limit: 0 });
    expect(page.entries).toHaveLength(1);
    const feed = await client.call('teams.activity', { team: teamIds.app });
    const dispatched = feed.entries.filter((entry) => entry.what.kind === 'dispatched');
    expect(dispatched.length).toBeGreaterThan(0);
    for (const entry of dispatched) {
      expect(entry.worker?.name).toBe('Work');
      expect(entry.role).toBeUndefined();
    }
    // The person's own call names no one.
    const [team] = await client.call('teams.list', null);
    await client.call('teams.createTasks', {
      team: teamIds.app,
      folder: team?.folders[0] ?? '',
      tasks: [{ title: '補文件', task: '補文件', role: 'research' }],
    });
    const again = await client.call('teams.activity', { team: teamIds.app });
    expect(again.entries.at(-1)).toMatchObject({ what: { kind: 'dispatched', count: 1 } });
    expect(again.entries.at(-1)?.worker).toBeUndefined();
    dispose();
  });

  it('counts the main conversations a 監工 runs in the members’ view, and says which', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    // Personal's one running task, from before teams.
    await client.call('team.cancel', { job: 't7k2a' });
    const personal = (await client.call('teams.workers', null)).find(
      (view) => 'account' in view.worker && view.worker.account === ids.personal,
    );
    expect(personal?.state).toBe('working');
    expect(personal?.leading?.length).toBeGreaterThan(0);
    expect(personal?.goals).toEqual(personal?.leading?.map((ref) => ref.goal));
    const led = personal?.leading?.filter((ref) => ref.team === teamIds.app).length ?? 0;
    expect(
      personal?.assignments.find((one) => one.team === teamIds.app && one.role === 'lead'),
    ).toMatchObject({ running: led });
    const goals = await client.call('teams.goals', { team: teamIds.app });
    expect(goals.every((goal) => goal.folder !== undefined)).toBe(true);
    dispose();
  });

  it('deletes a team with its tasks and main conversations only when asked to cancel them', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { client } = connection;
    latestMockTeams()?.seedSampleJobs();
    const removed: string[] = [];
    client.subscribe((event: DaemonEvent) => {
      if (event.event === 'team.jobRemoved') removed.push(event.data.id);
    });
    expect(
      await refusal(client.call('teams.delete', { team: teamIds.app, cancel: false })),
    ).toMatchObject({
      code: 'busy',
      params: { tasks: '2', goals: '2' },
    });
    expect(await client.call('teams.delete', { team: teamIds.app, cancel: true })).toBeNull();
    const jobs = await client.call('team.jobs', null);
    expect(jobs.some((job) => job.place?.team === teamIds.app)).toBe(false);
    expect(removed).toContain('tcd01');
    expect(removed).toContain('tops2');
    expect((await client.call('teams.list', null)).map((team) => team.id)).not.toContain(
      teamIds.app,
    );
    expect(await failure(client.call('teams.goals', { team: teamIds.app }))).toBe('not_found');
    connection.dispose();
  });
});
