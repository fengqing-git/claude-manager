import { describe, expect, it, vi } from 'vitest';
import type { DesktopAppBridge } from '@/ipc/desktopApp';
import { apiError, DaemonError } from '@/ipc/errors';
import { DesktopStatuses } from './desktopStatuses';
import { openDesktop } from './openDesktop';

function refusing(error: unknown): DesktopAppBridge {
  return {
    isSupported: true,
    open: () => Promise.reject(error),
    statuses: async () => [],
    onStatus: () => () => {},
  };
}

describe('opening an account’s Claude Desktop', () => {
  it('fails nothing when another Claude Manager shows it: a dialog asks about that', async () => {
    const bridge = refusing(
      new DaemonError(
        apiError('busy', 'Claude Desktop is already open for this account', {
          reason: 'open_elsewhere',
        }),
      ),
    );
    const store = new DesktopStatuses(bridge);
    const fail = vi.spyOn(store, 'fail');
    const report = vi.fn();
    await openDesktop(bridge, store, 'work', report);
    expect(fail).not.toHaveBeenCalled();
    expect(report).not.toHaveBeenCalled();
    expect(store.get('work')).toBeNull();
  });

  it('keeps any other refusal under the account', async () => {
    const bridge = refusing(new DaemonError(apiError('internal', 'no session')));
    const store = new DesktopStatuses(bridge);
    const report = vi.fn();
    await openDesktop(bridge, store, 'work', report);
    expect(store.get('work')).toMatchObject({ phase: 'failed', error: { code: 'internal' } });
    expect(report).not.toHaveBeenCalled();
  });
});
