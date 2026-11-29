import { describe, expect, it } from 'vitest';
import { HOME, ids } from './fixtures';
import { createMockConnection } from './index';

describe('mock project checks and review pacing', () => {
  it('keeps a project check, a review policy and a task risk', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const folder = `${HOME}/Developer/app`;
    const projects = await client.call('team.projects', { instance: ids.work });
    expect(projects[0]?.checkCommand).toBe('pnpm test && pnpm lint');
    const cleared = await client.call('team.setProject', {
      instance: ids.work,
      folder,
      checkCommand: '',
    });
    expect(cleared.checkCommand).toBeUndefined();
    await expect(
      client.call('team.setProject', { instance: ids.work, folder, checkTimeoutMinutes: 500 }),
    ).rejects.toThrow();

    const policy = await client.call('team.reviewPolicy', { instance: ids.work });
    expect(policy).toMatchObject({ checkRounds: 3, digestMinutes: 30, digestTasks: 5 });
    const faster = await client.call('team.setReviewPolicy', {
      instance: ids.work,
      digestMinutes: 0,
    });
    expect(faster).toMatchObject({ checkRounds: 3, digestMinutes: 0 });

    const [job] = await client.call('team.jobs', null);
    const risky = await client.call('team.setRisk', { job: job?.id ?? '', risk: 'high' });
    expect(risky.risk).toBe('high');
    dispose();
  });
});
