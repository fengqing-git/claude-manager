import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { SetupProgress, SetupState, SetupStep } from '../types';
import { createInitialState, ids, type MockInstance } from './fixtures';
import { createMockConnection } from './index';
import { MockRuntime } from './runtime';
import { APT_DOWNLOAD_BYTES, CLAUDE_CODE_BYTES, MockSetup } from './setup';
import { MockTraffic } from './traffic';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

interface Report {
  setup: SetupState;
  /** What the account's traffic was set to download when the step reported. */
  rate: number | null;
}

/** Runs Client A's setup to the end, keeping every report with the traffic it went with. */
async function runSetup(isSlow: boolean) {
  const runtime = new MockRuntime(createInitialState(), { live: false, latency: 0 });
  const entry = runtime.state.instances.find((candidate) => candidate.instance.id === ids.clientA);
  if (!entry) throw new Error('fixture');
  entry.status = { ...entry.status, state: { kind: 'running' } };
  const traffic = new MockTraffic(runtime);
  const setup = new MockSetup(runtime, traffic);
  let rate: number | null = null;
  const setDownload = traffic.setDownload.bind(traffic);
  vi.spyOn(traffic, 'setDownload').mockImplementation((instance, bytesPerSecond) => {
    if (instance === ids.clientA) rate = bytesPerSecond;
    setDownload(instance, bytesPerSecond);
  });
  const reports: Report[] = [];
  const setStatus = runtime.setStatus.bind(runtime);
  vi.spyOn(runtime, 'setStatus').mockImplementation((target: MockInstance, patch) => {
    if (target === entry && patch.setup) reports.push({ setup: patch.setup, rate });
    setStatus(target, patch);
  });

  if (isSlow) setup.slowDown(ids.clientA);
  const finished = setup.run(entry);
  await vi.advanceTimersByTimeAsync(10 * 60_000);
  await finished;
  return { entry, reports, rate };
}

function progressOf(reports: readonly Report[], step: SetupStep): (SetupProgress & Report)[] {
  return reports.flatMap((report) =>
    report.setup.kind === 'running' && report.setup.step === step && report.setup.progress
      ? [{ ...report, ...report.setup.progress }]
      : [],
  );
}

/** Each second's new bytes are what the traffic downloaded that second. */
function expectTrafficToMatch(progress: readonly (SetupProgress & Report)[]): void {
  for (const [index, current] of progress.entries()) {
    const previous = progress[index - 1];
    if (!previous || previous.attempt !== current.attempt || current.retryInSeconds) continue;
    expect(current.bytes - previous.bytes).toBe(current.rate);
  }
}

describe('the mock’s first-time setup', () => {
  it('installs the bundled packages quietly, then Claude Code with its size, after one stall', async () => {
    const { entry, reports, rate } = await runSetup(false);
    expect(progressOf(reports, 'packages')).toEqual([]);

    const claudeCode = progressOf(reports, 'claudeCode');
    expect(claudeCode.some((report) => report.retryInSeconds !== undefined)).toBe(true);
    expect(claudeCode.at(-1)).toMatchObject({
      attempt: 2,
      done: CLAUDE_CODE_BYTES,
      total: CLAUDE_CODE_BYTES,
    });
    const sized = claudeCode.filter((report) => report.attempt === 2 && report.total);
    expect(sized.map((report) => report.done)).toEqual(
      [...sized.map((report) => report.done)].sort((a, b) => (a ?? 0) - (b ?? 0)),
    );
    expectTrafficToMatch(claudeCode);

    expect(reports.at(-1)?.setup).toEqual({ kind: 'done' });
    expect(entry.provisioned).toBe(true);
    // The account goes back to its usual traffic.
    expect(rate).toBeNull();
  });

  it('crawls when slowed down: apt’s update, its packages, then Claude Code', async () => {
    const { reports } = await runSetup(true);

    const packages = progressOf(reports, 'packages');
    const update = packages.filter((report) => report.total === undefined);
    expect(update).toHaveLength(20);
    for (const report of update) {
      expect(report.rate).toBeGreaterThanOrEqual(12_000);
      expect(report.rate).toBeLessThanOrEqual(40_000);
    }
    const install = packages.filter((report) => report.total !== undefined);
    expect(install.every((report) => report.total === APT_DOWNLOAD_BYTES)).toBe(true);
    expect(install.length).toBeGreaterThan(40);
    expect(install.at(-1)?.done).toBe(APT_DOWNLOAD_BYTES);
    expectTrafficToMatch(packages);

    const claudeCode = progressOf(reports, 'claudeCode');
    const sized = claudeCode.filter((report) => report.total !== undefined);
    expect(sized.length).toBeGreaterThan(100);
    expect(sized.at(-1)?.done).toBe(CLAUDE_CODE_BYTES);
    expectTrafficToMatch(claudeCode);
    expect(reports.at(-1)?.setup).toEqual({ kind: 'done' });
  });

  it('is what the slow-setup scenario restarts the account into', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const setups: SetupState[] = [];
    connection.client.subscribe((event) => {
      if (event.event === 'instance.status' && event.data.instance === ids.clientA) {
        const { setup } = event.data.status;
        if (setup) setups.push(setup);
      }
    });
    await vi.advanceTimersByTimeAsync(0);

    connection.scenarios.slowSetup(3);
    await vi.advanceTimersByTimeAsync(60_000);
    const packages = setups.flatMap((setup) =>
      setup.kind === 'running' && setup.step === 'packages' && setup.progress
        ? [setup.progress]
        : [],
    );
    expect(packages[0]?.total).toBeUndefined();
    expect(packages.at(-1)?.total).toBe(APT_DOWNLOAD_BYTES);
    connection.dispose();
  });
});
