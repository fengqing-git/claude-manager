import { describe, expect, it } from 'vitest';
import type { DaemonEvent, TeamJob } from '../types';
import { createMockConnection } from './index';

function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const removed: string[] = [];
  connection.client.subscribe((event: DaemonEvent) => {
    if (event.event === 'team.jobRemoved') removed.push(event.data.id);
  });
  const jobs = () => connection.client.call('team.jobs', null);
  const remove = (
    ids: string[],
    options: Partial<{ cancel: boolean; clean: boolean; force: boolean }> = {},
  ) =>
    connection.client.call('team.delete', {
      jobs: ids,
      cancel: false,
      clean: false,
      force: false,
      ...options,
    });
  return { connection, removed, jobs, remove };
}

const ids = (list: TeamJob[]) => list.map((job) => job.id);

describe('the mock’s team.delete', () => {
  it('deletes an ended task and says so to every window', async () => {
    const { remove, jobs, removed, connection } = setup();
    expect(await remove(['tc8x2', 'nope'])).toEqual({
      deleted: ['tc8x2'],
      refused: [{ job: 'nope', reason: 'not_found', message: 'there is no such task' }],
    });
    expect(ids(await jobs())).not.toContain('tc8x2');
    expect(removed).toEqual(['tc8x2']);
    connection.dispose();
  });

  it('refuses a running task unless asked to cancel it first', async () => {
    const { remove, jobs, connection } = setup();
    const refused = await remove(['t7k2a']);
    expect(refused.refused[0]?.reason).toBe('running');
    expect(ids(await jobs())).toContain('t7k2a');
    expect((await remove(['t7k2a'], { cancel: true })).deleted).toEqual(['t7k2a']);
    connection.dispose();
  });

  it('needs force to clean up work that is not saved, and only then', async () => {
    const { remove, jobs, connection } = setup();
    const first = await remove(['t3q9b', 'ta2d4', 'ta3f9'], { clean: true });
    expect(first.deleted).toEqual(['ta3f9']);
    expect(first.refused.map((refusal) => [refusal.job, refusal.reason])).toEqual([
      ['t3q9b', 'needs_force'],
      ['ta2d4', 'needs_force'],
    ]);
    expect(first.refused[0]?.message).toMatch(/not committed/);
    expect(first.refused[1]?.message).toMatch(/not merged/);
    expect((await remove(['t3q9b'])).deleted).toEqual(['t3q9b']);
    expect((await remove(['ta2d4'], { clean: true, force: true })).deleted).toEqual(['ta2d4']);
    expect(ids(await jobs())).not.toContain('ta2d4');
    connection.dispose();
  });
});
