import { describe, expect, it } from 'vitest';
import type { DaemonEvent } from '../types';
import { ids } from './fixtures';
import { createMockConnection } from './index';

describe('browser mock contract', () => {
  it('defaults to the unavailable native gate and leaves Linux stopped', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    try {
      const result = await connection.client.call('browser.open', { instance: ids.research });
      expect(result).toMatchObject({ state: 'blocked', unavailable: 'coreMissing' });
      expect(
        (await connection.client.call('instance.get', { instance: ids.research })).status.state
          .kind,
      ).toBe('stopped');
    } finally {
      connection.dispose();
    }
  });

  it('only simulates success in explicit test mode, reuses it, and isolates accounts', async () => {
    const connection = createMockConnection({ live: false, latency: 0, browserTestMode: true });
    const events: DaemonEvent[] = [];
    connection.client.subscribe((event) => events.push(event));
    try {
      await connection.client.call('browser.open', { instance: ids.research });
      await connection.client.call('browser.open', { instance: ids.research });
      const statuses = events.filter((event) => event.event === 'browser.status');
      expect(statuses.map((event) => event.data.state)).toEqual(['starting', 'running']);
      expect((await connection.client.call('browser.status', { instance: ids.work })).state).toBe(
        'stopped',
      );
      const snapshot = await connection.client.call('system.snapshot', null);
      expect(snapshot.browsers.find((status) => status.instance === ids.research)?.state).toBe(
        'running',
      );
      expect(
        snapshot.instances.find((view) => view.instance.id === ids.research)?.status.state.kind,
      ).toBe('stopped');
      await connection.client.call('browser.close', { instance: ids.research });
      expect(
        (await connection.client.call('browser.status', { instance: ids.research })).state,
      ).toBe('stopped');
    } finally {
      connection.dispose();
    }
  });

  it('stops a browser even when the account’s Linux is already stopped', async () => {
    const connection = createMockConnection({ live: false, latency: 0, browserTestMode: true });
    try {
      await connection.client.call('browser.open', { instance: ids.research });
      await connection.client.call('instance.stop', { instance: ids.research });
      expect(
        (await connection.client.call('browser.status', { instance: ids.research })).state,
      ).toBe('stopped');
    } finally {
      connection.dispose();
    }
  });

  it('rejects unsafe URL requests without putting their contents in errors', async () => {
    const connection = createMockConnection({ live: false, latency: 0, browserTestMode: true });
    try {
      await expect(
        connection.client.call('browser.open', {
          instance: ids.research,
          url: 'javascript:private-test-value',
        }),
      ).rejects.toMatchObject({
        apiError: { code: 'invalid_request', message: 'invalid browser URL' },
      });
    } finally {
      connection.dispose();
    }
  });
});
