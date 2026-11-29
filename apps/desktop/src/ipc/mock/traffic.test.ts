import { describe, expect, it } from 'vitest';
import type { DaemonEvent, TrafficSample } from '../types';
import { createInitialState, ids } from './fixtures';
import { MockRuntime } from './runtime';
import { MockTraffic } from './traffic';

async function setup() {
  const runtime = new MockRuntime(createInitialState(), { live: false, latency: 0 });
  runtime.setConnection('connected');
  const samples: TrafficSample[] = [];
  runtime.subscribe((event: DaemonEvent) => {
    if (event.event === 'instance.traffic') samples.push(event.data);
  });
  const traffic = new MockTraffic(runtime);
  const tick = async () => {
    samples.length = 0;
    traffic.tick();
    await Promise.resolve();
    await Promise.resolve();
    return [...samples];
  };
  return { runtime, traffic, tick };
}

describe('the mock’s traffic', () => {
  it('samples running accounts only, with totals that grow, and ends a stopped run at zero', async () => {
    const { runtime, traffic, tick } = await setup();
    const first = await tick();
    // Work and Personal run; Client A is still starting and Research is stopped.
    expect(first.map((sample) => sample.instance).sort()).toEqual([ids.work, ids.personal].sort());
    const work = first.find((sample) => sample.instance === ids.work);
    if (!work) throw new Error('no sample');
    expect(work.received).toBeGreaterThan(0);

    const second = (await tick()).find((sample) => sample.instance === ids.work);
    expect(second?.received).toBeGreaterThanOrEqual(work.received + (second?.down ?? 0) - 1);

    traffic.setHeavy(ids.work, true);
    const heavy = (await tick()).find((sample) => sample.instance === ids.work);
    expect(heavy?.down).toBeGreaterThan(1_000_000);

    const entry = runtime.state.instances.find((candidate) => candidate.instance.id === ids.work);
    if (!entry) throw new Error('fixture');
    runtime.setStatus(entry, { state: { kind: 'stopped' } });
    const closing = (await tick()).filter((sample) => sample.instance === ids.work);
    expect(closing).toEqual([expect.objectContaining({ up: 0, down: 0 })]);
    expect((await tick()).some((sample) => sample.instance === ids.work)).toBe(false);
  });

  it('follows a setup download: its speed, or quiet at zero', async () => {
    const { traffic, tick } = await setup();
    const work = async () => (await tick()).find((sample) => sample.instance === ids.work);

    traffic.setDownload(ids.work, 30_000);
    const downloading = await work();
    expect(downloading?.down).toBeGreaterThanOrEqual(30_000);
    expect(downloading?.down).toBeLessThanOrEqual(30_900);

    traffic.setDownload(ids.work, 0);
    for (let second = 0; second < 5; second += 1) {
      const quiet = await work();
      expect(quiet?.down).toBeLessThan(1_000);
      expect(quiet?.up).toBeLessThan(1_000);
    }
  });
});
