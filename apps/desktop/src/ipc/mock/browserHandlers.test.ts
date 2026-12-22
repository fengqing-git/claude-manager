import { describe, expect, it } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import type { DaemonEvent } from '../types';
import { ids } from './fixtures';
import { createMockConnection } from './index';

/** Lets the events the mock sent arrive. */
const delivered = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('browser mock contract', () => {
  it.each([
    ['on a Mac', 'mac'],
    ['on Windows', 'windows'],
  ] as const)('hands pages to the Google Chrome in Linux %s', async (_, platform) => {
    pretendPlatform(platform);
    const connection = createMockConnection({ live: false, latency: 0 });
    try {
      const result = await connection.client.call('browser.open', { instance: ids.research });
      expect(result).toMatchObject({ state: 'stopped', unavailable: null });
      expect(
        (await connection.client.call('instance.get', { instance: ids.research })).status.state
          .kind,
      ).toBe('stopped');
      const snapshot = await connection.client.call('system.snapshot', null);
      expect(snapshot.guestBrowser).toBe(true);
      expect(snapshot.browsers).toEqual([]);
    } finally {
      connection.dispose();
    }
  });

  it('tells of pages Linux asks for while Chrome is closed, until the person opens it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const events: DaemonEvent[] = [];
    connection.client.subscribe((event) => events.push(event));
    const wanted = () =>
      events.flatMap((event) => (event.event === 'desktop.wanted' ? [event.data] : []));
    try {
      await connection.client.call('system.snapshot', null);
      connection.scenarios.pageFromLinux(4);
      await delivered();
      expect(wanted()).toEqual([{ instance: ids.research, app: 'chrome', fromGuest: true }]);
      expect((await connection.client.call('system.snapshot', null)).desktopWanted).toEqual(
        wanted(),
      );
      // The person opens it: the shell's Chrome comes up and takes what waited.
      await connection.client.call('browser.open', { instance: ids.research });
      await delivered();
      expect(wanted()[1]).toEqual({ instance: ids.research, app: 'chrome' });
      expect((await connection.client.call('system.snapshot', null)).desktopWanted).toEqual([]);
      expect(await connection.desktopApp.statuses()).toContainEqual({
        instance: ids.research,
        app: 'chrome',
        phase: 'running',
      });
      // Open, Chrome shows the next page itself.
      connection.scenarios.pageFromLinux(4);
      await delivered();
      expect(wanted()).toHaveLength(2);
    } finally {
      connection.dispose();
    }
  });

  it('says `stopped` of every account’s browser, open or closed', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const events: DaemonEvent[] = [];
    connection.client.subscribe((event) => events.push(event));
    try {
      await connection.client.call('browser.open', { instance: ids.research });
      expect(
        (await connection.client.call('browser.status', { instance: ids.research })).state,
      ).toBe('stopped');
      expect(
        (await connection.client.call('browser.close', { instance: ids.research })).state,
      ).toBe('stopped');
      await delivered();
      expect(events.some((event) => event.event === 'browser.status')).toBe(false);
    } finally {
      connection.dispose();
    }
  });

  it('opens only files of the account’s folders', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { client } = connection;
    try {
      const folder = (await client.call('folder.list', null)).find(
        ({ instances }) => instances.length > 0,
      );
      const [instance] = folder?.instances ?? [];
      if (!folder || !instance) throw new Error('the fixtures share a folder');
      const open = (path: string) => client.call('browser.openFile', { instance, path });
      expect(await open(`${folder.path}/index.html`)).toMatchObject({ state: 'stopped' });
      for (const path of [`${folder.path}/../index.html`, '/etc/hosts', 'index.html']) {
        await expect(open(path)).rejects.toMatchObject({ apiError: { code: 'invalid_request' } });
      }
    } finally {
      connection.dispose();
    }
  });

  it('rejects unsafe URL requests without putting their contents in errors', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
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
