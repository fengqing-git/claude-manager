import { describe, expect, it } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import type { DaemonEvent } from '../types';
import { ids } from './fixtures';
import { createMockConnection } from './index';

/** Lets the events the mock sent arrive. */
const delivered = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('browser mock contract', () => {
  it('keeps the browser of this computer until the team browser is on', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    try {
      const result = await connection.client.call('browser.open', { instance: ids.research });
      expect(result).toMatchObject({ state: 'blocked', unavailable: 'coreMissing' });
      expect((await connection.client.call('system.snapshot', null)).guestBrowser).toBe(false);
    } finally {
      connection.dispose();
    }
  });

  it('hands pages to the Google Chrome in Linux with the team browser on', async () => {
    const connection = createMockConnection({ live: false, latency: 0, guestBrowser: true });
    try {
      const result = await connection.client.call('browser.open', { instance: ids.research });
      expect(result).toMatchObject({ state: 'stopped', unavailable: null });
      expect(
        (await connection.client.call('instance.get', { instance: ids.research })).status.state
          .kind,
      ).toBe('stopped');
    } finally {
      connection.dispose();
    }
  });

  it('tells clients when the team browser turns on or off, and has it in the snapshot', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const events: DaemonEvent[] = [];
    connection.client.subscribe((event) => events.push(event));
    try {
      await connection.client.call('system.snapshot', null);
      connection.scenarios.guestBrowser(true);
      connection.scenarios.guestBrowser(true);
      await delivered();
      expect((await connection.client.call('system.snapshot', null)).guestBrowser).toBe(true);
      expect((await connection.client.call('browser.open', { instance: ids.research })).state).toBe(
        'stopped',
      );
      connection.scenarios.guestBrowser(false);
      await delivered();
      expect(
        events.flatMap((event) => (event.event === 'browser.guest' ? [event.data] : [])),
      ).toEqual([{ isActive: true }, { isActive: false }]);
      expect(events.find((event) => event.event === 'snapshot')?.data).toMatchObject({
        guestBrowser: false,
      });
    } finally {
      connection.dispose();
    }
  });

  it('tells of pages Linux asks for while Chrome is closed, until the person opens it', async () => {
    const connection = createMockConnection({ live: false, latency: 0, guestBrowser: true });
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
      // Turned off, nothing waits any more.
      connection.scenarios.pageFromLinux(1);
      connection.scenarios.guestBrowser(false);
      expect((await connection.client.call('system.snapshot', null)).desktopWanted).toEqual([]);
    } finally {
      connection.dispose();
    }
  });

  it.each([
    ['on Windows', false],
    ['in test mode', true],
  ])('keeps the browser of this computer %s, whatever the switch says', async (_, testMode) => {
    if (!testMode) pretendPlatform('windows');
    const connection = createMockConnection({
      live: false,
      latency: 0,
      guestBrowser: true,
      browserTestMode: testMode,
    });
    const events: DaemonEvent[] = [];
    connection.client.subscribe((event) => events.push(event));
    try {
      expect((await connection.client.call('system.snapshot', null)).guestBrowser).toBe(false);
      connection.scenarios.guestBrowser(false);
      connection.scenarios.guestBrowser(true);
      await delivered();
      expect(events.some((event) => event.event === 'browser.guest')).toBe(false);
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
