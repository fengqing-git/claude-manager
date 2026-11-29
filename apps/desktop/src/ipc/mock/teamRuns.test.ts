import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DaemonEvent, TeamJobEvents } from '../types';
import { createMockConnection } from './index';

describe('the live preview’s running tasks', () => {
  beforeEach(() => {
    vi.useFakeTimers({
      toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'],
    });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('stream their scripts for a few minutes, step by step, then finish', async () => {
    const { client, dispose } = createMockConnection({ live: true, latency: 0 });
    const batches: TeamJobEvents[] = [];
    const steps: string[] = [];
    client.subscribe((event: DaemonEvent) => {
      if (event.event === 'team.jobEvents' && event.data.job === 't7k2a') batches.push(event.data);
      if (event.event === 'team.job' && event.data.id === 't7k2a' && event.data.step) {
        steps.push(event.data.step);
      }
    });
    await vi.advanceTimersByTimeAsync(300);
    const start = await client.call('team.transcript', { job: 't7k2a' });
    await vi.advanceTimersByTimeAsync(60_000);
    const job = async () =>
      (await client.call('team.jobs', null)).find((one) => one.id === 't7k2a');
    expect((await job())?.state).toBe('working');
    const seen = batches.flatMap((batch) => batch.events.map((event) => event.seq));
    expect(seen[0]).toBe(start.next);
    expect(seen).toEqual([...seen].sort((a, b) => a - b));
    expect(batches.every((batch) => batch.input.isLive)).toBe(true);
    expect(steps).toContain('Edit src/login/LoginForm.tsx');
    await vi.advanceTimersByTimeAsync(300_000);
    expect((await job())?.state).toBe('done');
    const last = batches.at(-1)?.events.at(-1);
    expect(last?.item).toMatchObject({ kind: 'finished', isError: false });
    dispose();
  });
});
