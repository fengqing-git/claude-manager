import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { crewIds, latestMockCrew } from '.';

const project = crewIds.app;

function connect({ showcase = false } = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (showcase) latestMockCrew()?.showOps();
  return connection.client;
}

describe('the sample dashboard', () => {
  it('is empty while the project has no command', async () => {
    const client = connect();
    expect(await client.call('crew.dashboard', { project })).toEqual({
      project,
      hasCommand: false,
      metrics: [],
      problems: [],
    });
  });

  it('holds numbers with days missed, a status and one metric printed wrong', async () => {
    const client = connect({ showcase: true });
    const dashboard = await client.call('crew.dashboard', { project });
    expect(dashboard.hasCommand).toBe(true);
    expect(dashboard.status).toBe('green');
    expect(dashboard.metrics.map((metric) => metric.key)).toEqual([
      'merged',
      'queue',
      'coverage',
      'bundle',
      'prs',
    ]);
    for (const metric of dashboard.metrics) {
      expect(metric.days.length).toBeLessThanOrEqual(30);
      expect(metric.days.at(-1)?.value).toBe(metric.value);
      const days = metric.days.map((each) => each.day);
      expect([...days].sort()).toEqual(days);
    }
    expect(dashboard.metrics[0]?.days).toHaveLength(27);
    expect(dashboard.problems).toEqual([{ kind: 'metric', metric: 6, fault: 'value' }]);
    expect(dashboard.readAt).toBe(dashboard.checkedAt);
    expect(dashboard.isChecking).toBeUndefined();
  });

  it('runs a check on request, once at a time', async () => {
    const client = connect({ showcase: true });
    const asked = await client.call('crew.dashboard', { project, refresh: true });
    expect(asked.isChecking).toBe(true);
    expect((await client.call('crew.dashboard', { project, refresh: true })).isChecking).toBe(true);
    expect((await client.call('crew.dashboard', { project })).readAt).toBe(asked.readAt);
  });
});
