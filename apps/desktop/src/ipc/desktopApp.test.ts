import { describe, expect, it } from 'vitest';
import {
  type DesktopAppBridge,
  desktopAppFor,
  isNotClosed,
  isOpenElsewhere,
  parseDesktopStatus,
  provideDesktopApp,
} from './desktopApp';
import { DaemonError } from './errors';
import { createMockConnection } from './mock';

describe('Claude Desktop statuses from the shell', () => {
  it('keeps the fields each phase brings', () => {
    expect(
      parseDesktopStatus({ instance: 'a', phase: 'installing', received: 42, total: 184 }),
    ).toEqual({ instance: 'a', phase: 'installing', received: 42, total: 184 });
    expect(
      parseDesktopStatus({ instance: 'a', phase: 'starting', bootPhase: 'checkingProxy' }),
    ).toEqual({ instance: 'a', phase: 'starting', bootPhase: 'checkingProxy' });
    const error = { code: 'download_failed', message: 'apt', params: { component: 'x' } };
    expect(parseDesktopStatus({ instance: 'a', phase: 'failed', error })).toEqual({
      instance: 'a',
      phase: 'failed',
      error,
    });
  });

  it('says which statuses are of an account’s Chrome', () => {
    expect(parseDesktopStatus({ instance: 'a', phase: 'running', app: 'chrome' })).toEqual({
      instance: 'a',
      app: 'chrome',
      phase: 'running',
    });
    expect(parseDesktopStatus({ instance: 'a', phase: 'running', app: 'claude' })).toEqual({
      instance: 'a',
      phase: 'running',
    });
    // An app this window doesn't know must not pass for Claude Desktop.
    expect(parseDesktopStatus({ instance: 'a', phase: 'running', app: 'safari' })).toBeNull();
  });

  it('drops what it cannot trust', () => {
    for (const value of [
      null,
      'running',
      { phase: 'running' },
      { instance: '', phase: 'running' },
      { instance: 'a'.repeat(129), phase: 'running' },
      { instance: 'a', phase: 'minimized' },
      { instance: 7, phase: 'running' },
    ]) {
      expect(parseDesktopStatus(value)).toBeNull();
    }
    expect(
      parseDesktopStatus({
        instance: 'a',
        phase: 'installing',
        received: -1,
        total: Number.NaN,
        bootPhase: 'dancing',
      }),
    ).toEqual({ instance: 'a', phase: 'installing' });
  });

  it('still explains a failure that came without an error', () => {
    expect(parseDesktopStatus({ instance: 'a', phase: 'failed', error: 'boom' })?.error).toEqual({
      code: 'internal',
      message: 'Claude Desktop stopped without saying why',
    });
  });

  it('uses the bridge the mock provided, and none outside the shell otherwise', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    try {
      expect(desktopAppFor(connection.host)).toBe(connection.desktopApp);
      const other = createMockConnection({ live: false, latency: 0 });
      const bridge: DesktopAppBridge = {
        isSupported: true,
        open: async () => {},
        statuses: async () => [],
        onStatus: () => () => {},
      };
      provideDesktopApp(other.host, bridge);
      expect(desktopAppFor(other.host)).toBe(bridge);
      other.dispose();
      const bare = { ...connection.host };
      const fallback = desktopAppFor(bare);
      expect(fallback.isSupported).toBe(false);
      await expect(fallback.open('a')).rejects.toMatchObject({
        apiError: { code: 'invalid_request' },
      });
      // Where Claude Desktop can't show, nothing here can close it either.
      expect(fallback.close).toBeUndefined();
    } finally {
      connection.dispose();
    }
  });

  it('closes an account’s Claude Desktop in the mock as the shell does, answering once it is over', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const work = '0192f7a0-0001-7000-8000-000000000001';
    try {
      const heard: string[] = [];
      connection.desktopApp.onStatus((status) => heard.push(status.phase));
      await connection.desktopApp.open(work);
      expect(await connection.desktopApp.statuses()).toMatchObject([{ phase: 'running' }]);
      await connection.desktopApp.close(work);
      expect(await connection.desktopApp.statuses()).toEqual([]);
      await Promise.resolve();
      expect(heard.at(-1)).toBe('closed');
      // Nothing open: nothing to do.
      await connection.desktopApp.close(work);
    } finally {
      connection.dispose();
    }
  });
});

describe('an account’s app another Claude Manager shows', () => {
  it('is told apart by the reason the shell marks it with', () => {
    const elsewhere = {
      code: 'busy' as const,
      message: 'Google Chrome is already open for this account',
      params: { account: '1', reason: 'open_elsewhere', app: 'chrome' },
    };
    expect(isOpenElsewhere(elsewhere)).toBe(true);
    expect(isOpenElsewhere(new DaemonError(elsewhere))).toBe(true);
    expect(isOpenElsewhere({ code: 'busy', message: 'the account is busy' })).toBe(false);
    expect(isOpenElsewhere(undefined)).toBe(false);
    const stuck = { code: 'busy' as const, message: 'x', params: { reason: 'not_closed' } };
    expect(isNotClosed(new DaemonError(stuck))).toBe(true);
    expect(isNotClosed(new DaemonError(elsewhere))).toBe(false);
  });

  it('only opens in the mock, where nothing else shows it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const work = '0192f7a0-0001-7000-8000-000000000001';
    try {
      await connection.desktopApp.takeOver(work, 'chrome');
      await connection.desktopApp.takeOver(work);
      expect(await connection.desktopApp.statuses()).toEqual([
        { instance: work, phase: 'running' },
        { instance: work, app: 'chrome', phase: 'running' },
      ]);
    } finally {
      connection.dispose();
    }
  });
});
