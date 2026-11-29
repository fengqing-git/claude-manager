import { describe, expect, it } from 'vitest';
import { ids } from './fixtures';
import { createMockConnection } from './index';

describe('mock work orders', () => {
  it('queue by priority, wait for dependencies, and keep every review', async () => {
    const { client, dispose } = createMockConnection({
      live: false,
      latency: 0,
      oldCollaboration: true,
    });
    await client.call('team.setFactory', { instance: ids.work, running: false });
    const created = await client.call('team.create', {
      instance: ids.work,
      folder: '/Users/me/app',
      tasks: [
        { title: 'One', task: 'Do one' },
        { title: 'Two', task: 'Do two', priority: 'urgent', dependsOn: ['#1'] },
      ],
    });
    expect(created.map((job) => job.state)).toEqual(['queued', 'queued']);
    expect(created[1]?.dependsOn).toEqual([created[0]?.id]);
    expect(created[1]?.number).toBe((created[0]?.number ?? 0) + 1);
    const settings = await client.call('team.get', { instance: ids.work });
    expect(settings.factoryRunning).toBe(false);

    const history = await client.call('team.history', { job: created[0]?.id ?? '' });
    expect(history.task).toBe('Do one');
    expect(history.entries.map((entry) => entry.kind)).toEqual(['created']);
    dispose();
  });
});

describe('mock work orders once tasks are handed out in teams', () => {
  it('refuses new tasks the old way', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const made = client.call('team.create', {
      instance: ids.work,
      folder: '/Users/me/app',
      tasks: [{ title: 'One', task: 'Do one' }],
    });
    await expect(made).rejects.toMatchObject({
      apiError: { code: 'invalid_request', params: { reason: 'handed_out_in_team' } },
    });
    dispose();
  });
});

describe('mock prerequisites', () => {
  it('stop a task whose prerequisite is cancelled, and let it go once removed', async () => {
    const { client, dispose } = createMockConnection({
      live: false,
      latency: 0,
      oldCollaboration: true,
    });
    await client.call('team.setFactory', { instance: ids.work, running: false });
    const [first, second] = await client.call('team.create', {
      instance: ids.work,
      folder: '/Users/me/app',
      tasks: [
        { title: 'One', task: 'Do one' },
        { title: 'Two', task: 'Do two', dependsOn: ['#1'] },
      ],
    });
    await client.call('team.cancel', { job: first?.id ?? '' });
    // The queue looks again, as it does every few seconds.
    await client.call('team.setFactory', { instance: ids.work, running: false });
    const jobs = await client.call('team.jobs', null);
    const stuck = jobs.find((job) => job.id === second?.id);
    expect(stuck?.waiting).toEqual({ reason: 'dependency_dropped', jobs: [first?.id] });
    const freed = await client.call('team.update', { job: second?.id ?? '', dependsOn: [] });
    expect(freed.waiting?.reason).not.toBe('dependency_dropped');
    dispose();
  });
});

describe('mock retries', () => {
  it('a failed task is queued again with its note cleared, and only once', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const jobs = await client.call('team.jobs', null);
    const failed = jobs.find((job) => job.state === 'failed' && job.noteKind === 'signed_out');
    expect(failed?.note).toContain('再試一次');
    const retried = await client.call('team.retry', { job: failed?.id ?? '' });
    expect(['queued', 'starting']).toContain(retried.state);
    expect(retried.note).toBeUndefined();
    expect(retried.noteKind).toBeUndefined();
    expect(retried.round).toBe(failed?.round);
    const history = await client.call('team.history', { job: retried.id });
    expect(history.entries.at(-1)).toMatchObject({ kind: 'retry', by: 'user' });
    await expect(client.call('team.retry', { job: retried.id })).rejects.toThrow();
    const done = jobs.find((job) => job.state === 'done');
    await expect(client.call('team.retry', { job: done?.id ?? '' })).rejects.toThrow();
    dispose();
  });

  it('a task without a worktree moves to another folder; one with a worktree does not', async () => {
    const { client, dispose } = createMockConnection({
      live: false,
      latency: 0,
      oldCollaboration: true,
    });
    await client.call('team.setFactory', { instance: ids.work, running: false });
    const [queued] = await client.call('team.create', {
      instance: ids.work,
      folder: '/Users/me/app',
      tasks: [{ title: 'Move me', task: 'Do it' }],
    });
    const moved = await client.call('team.update', {
      job: queued?.id ?? '',
      folder: '/Users/me/other',
    });
    expect(moved.folder).toBe('/Users/me/other');
    const jobs = await client.call('team.jobs', null);
    const placed = jobs.find((job) => job.state === 'failed' && job.worktree);
    await expect(
      client.call('team.update', { job: placed?.id ?? '', folder: '/Users/me/other' }),
    ).rejects.toThrow(/worktree/);
    dispose();
  });
});

describe('mock questions', () => {
  it('an answer puts the task back at the head of its queue', async () => {
    const { client, dispose } = createMockConnection({ live: true, latency: 0 });
    const jobs = await client.call('team.jobs', null);
    const asking = jobs.find((job) => job.state === 'waiting_answer');
    expect(asking?.question?.id).toBe('qk2m7x');
    await expect(
      client.call('team.answer', { job: asking?.id ?? '', question: 'other', answer: 'x' }),
    ).rejects.toThrow();
    const answered = await client.call('team.answer', {
      job: asking?.id ?? '',
      question: 'qk2m7x',
      answer: '用 .env.test 裡的 PAY_SIGNING_KEY',
    });
    expect(answered.question).toBeUndefined();
    const history = await client.call('team.history', { job: answered.id });
    expect(history.entries.at(-1)?.kind).toBe('answer');
    dispose();
  });
});

describe('mock reassignment', () => {
  it('hands a paused task on in its worktree, branch and conversation', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const paused = (await client.call('team.jobs', null)).find((job) => job.state === 'paused');
    expect(paused?.helper).toBe(ids.personal);
    const freed = await client.call('team.reassign', { job: paused?.id ?? '' });
    expect(freed).toMatchObject({
      state: 'queued',
      branch: paused?.branch,
      worktree: paused?.worktree,
      session: paused?.session,
    });
    expect(freed.helper).toBeUndefined();
    const history = await client.call('team.history', { job: paused?.id ?? '' });
    expect(history.entries.at(-1)).toMatchObject({
      kind: 'reassigned',
      by: 'user',
      from: { helper: ids.personal, name: 'Personal' },
      contextLost: false,
    });
    dispose();
  });

  it('starts a failed task with the next account it may go to, and names it', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const failed = (await client.call('team.jobs', null)).find(
      (job) => job.state === 'failed' && job.helper === ids.work,
    );
    await client.call('team.reassign', { job: failed?.id ?? '' });
    const started = (await client.call('team.jobs', null)).find((job) => job.id === failed?.id);
    // Client A lists Work and Research; it left Work.
    expect(started).toMatchObject({ state: 'starting', helper: ids.research });
    expect(started?.worktree).toBe(failed?.worktree);
    const history = await client.call('team.history', { job: failed?.id ?? '' });
    expect(history.entries.at(-1)).toMatchObject({
      kind: 'reassigned',
      from: { helper: ids.work },
      to: { helper: ids.research, name: 'Research' },
    });
    dispose();
  });

  it('refuses a running task, and one that ended', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const jobs = await client.call('team.jobs', null);
    const working = jobs.find((job) => job.state === 'working' && job.helper);
    const done = jobs.find((job) => job.state === 'done');
    await expect(client.call('team.reassign', { job: working?.id ?? '' })).rejects.toThrow(
      /pause or cancel it first/,
    );
    await expect(client.call('team.reassign', { job: done?.id ?? '' })).rejects.toThrow(
      'only a task that waits, paused or failed can go to someone else',
    );
    dispose();
  });
});
