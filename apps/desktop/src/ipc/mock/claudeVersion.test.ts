import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { InstancePatch } from '../types';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  // The mock connects on its next tick.
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

const call: MockConnection['client']['call'] = (method, params) =>
  connection.client.call(method, params);

async function account(id: string) {
  return call('instance.get', { instance: id });
}

const update = (id: string, patch: InstancePatch) => call('instance.update', { id, patch });

/** Starts or stops an account and lets the mock's timers run until it settles. */
async function settle<T>(promise: Promise<T>): Promise<T> {
  await vi.advanceTimersByTimeAsync(60_000);
  return promise;
}

describe('the mock daemon’s Claude Code version', () => {
  it('holds a new account to the version asked for, trimmed, or follows the latest', async () => {
    // Each account goes again, so the list stays as it was.
    const createAndRemove = async (claudeVersion?: string) => {
      const view = await call('instance.create', { name: 'Fresh', claudeVersion });
      const { id, slot } = view.instance;
      await settle(call('instance.delete', { id, confirm: `claude${slot}` }));
      return view.instance;
    };
    expect((await createAndRemove(' 2.1.330 ')).claudeVersion).toBe('2.1.330');
    for (const claudeVersion of [undefined, 'latest', 'LATEST', '']) {
      const instance = await createAndRemove(claudeVersion);
      expect('claudeVersion' in instance, String(claudeVersion)).toBe(false);
    }
  });

  it('refuses a version that is no version, or too old, and creates nothing', async () => {
    const before = (await call('instance.list', null)).length;
    for (const version of ['2.1', 'v2.1.330', '2.01.330', '2.1.330-beta']) {
      await expect(
        call('instance.create', { name: 'Odd', claudeVersion: version }),
      ).rejects.toMatchObject({
        apiError: { code: 'invalid_claude_version', params: { version } },
      });
    }
    await expect(
      call('instance.create', { name: 'Old', claudeVersion: '2.1.300' }),
    ).rejects.toMatchObject({
      apiError: {
        code: 'claude_version_too_old',
        params: { version: '2.1.300', minimum: '2.1.325' },
      },
    });
    expect(await call('instance.list', null)).toHaveLength(before);
  });

  it('pins and unpins in the settings, refusing bad versions without a change', async () => {
    await update(ids.research, { claudeVersion: { kind: 'pin', value: '2.1.1000' } });
    expect((await account(ids.research)).instance.claudeVersion).toBe('2.1.1000');

    await expect(
      update(ids.research, { claudeVersion: { kind: 'pin', value: '2.1.99' } }),
    ).rejects.toMatchObject({ apiError: { code: 'claude_version_too_old' } });
    await expect(
      update(ids.research, { claudeVersion: { kind: 'pin', value: 'latest' } }),
    ).rejects.toMatchObject({ apiError: { code: 'invalid_claude_version' } });
    expect((await account(ids.research)).instance.claudeVersion).toBe('2.1.1000');

    await update(ids.research, { claudeVersion: { kind: 'latest' } });
    const view = await account(ids.research);
    expect('claudeVersion' in view.instance).toBe(false);
    // Stopped, the change simply applies at the next start.
    expect(view.status.pendingRestart).toBe(false);
  });

  it('waits for a restart when the version changes while the account runs', async () => {
    await update(ids.work, { claudeVersion: { kind: 'latest' } });
    expect((await account(ids.work)).status.pendingRestart).toBe(false);

    await update(ids.work, { claudeVersion: { kind: 'pin', value: '2.1.330' } });
    const view = await account(ids.work);
    expect(view.status.pendingRestart).toBe(true);
    // Linux still runs what this start installed, following the latest.
    expect(view.status.claudeCode).toEqual({ version: '2.1.331' });

    const restarted = await settle(call('instance.restart', { instance: ids.work, wait: true }));
    expect(restarted.pendingRestart).toBe(false);
    expect(restarted.claudeCode).toEqual({ version: '2.1.330', pinned: '2.1.330' });
  });

  it('reports what runs only while Linux runs', async () => {
    expect((await account(ids.research)).status.claudeCode).toBeUndefined();
    const latest = await settle(call('instance.start', { instance: ids.research, wait: true }));
    expect(latest.claudeCode).toEqual({ version: '2.1.331' });

    await settle(call('instance.stop', { instance: ids.research }));
    expect((await account(ids.research)).status.claudeCode).toBeUndefined();
  });

  it('fails setup for a version with no release, naming the account and the version', async () => {
    await update(ids.research, { claudeVersion: { kind: 'pin', value: '2.1.999' } });
    const status = await settle(call('instance.start', { instance: ids.research, wait: true }));
    expect(status.state).toEqual({ kind: 'running' });
    expect(status.setup).toEqual({
      kind: 'failed',
      error: expect.objectContaining({
        code: 'claude_version_unavailable',
        params: { account: 'Research', version: '2.1.999' },
      }),
    });
    expect(status.claudeCode).toEqual({ pinned: '2.1.999' });
  });
});
