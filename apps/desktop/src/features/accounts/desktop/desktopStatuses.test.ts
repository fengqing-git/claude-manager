import { describe, expect, it, vi } from 'vitest';
import type { DesktopAppBridge, DesktopStatus } from '@/ipc/desktopApp';
import { DesktopStatuses } from './desktopStatuses';

function fakeBridge(initial: DesktopStatus[] = []) {
  let resolveList: (list: DesktopStatus[]) => void = () => {};
  const listeners = new Set<(status: DesktopStatus) => void>();
  const bridge: DesktopAppBridge = {
    isSupported: true,
    open: async () => {},
    statuses: vi.fn(
      () =>
        new Promise<DesktopStatus[]>((resolve) => {
          resolveList = resolve;
        }),
    ),
    onStatus: vi.fn((listener: (status: DesktopStatus) => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    }),
  };
  return {
    bridge,
    send: (status: DesktopStatus) => {
      for (const listener of listeners) listener(status);
    },
    answer: async (list: DesktopStatus[] = initial) => {
      resolveList(list);
      await Promise.resolve();
      await Promise.resolve();
    },
  };
}

describe('Claude Desktop statuses in the window', () => {
  it('listens once and fills in from the shell when first read', async () => {
    const shell = fakeBridge();
    const store = new DesktopStatuses(shell.bridge);
    const first = vi.fn();
    const stopFirst = store.subscribe(first);
    store.subscribe(vi.fn());
    expect(shell.bridge.onStatus).toHaveBeenCalledTimes(1);
    expect(shell.bridge.statuses).toHaveBeenCalledTimes(1);
    await shell.answer([{ instance: 'work', phase: 'running' }]);
    expect(store.get('work')).toEqual({ instance: 'work', phase: 'running' });
    expect(first).toHaveBeenCalled();
    stopFirst();
  });

  it('trusts what it heard over an older list', async () => {
    const shell = fakeBridge();
    const store = new DesktopStatuses(shell.bridge);
    store.subscribe(() => {});
    shell.send({ instance: 'work', phase: 'opening' });
    await shell.answer([{ instance: 'work', phase: 'installing', received: 1 }]);
    expect(store.get('work')?.phase).toBe('opening');
  });

  it('leaves an account’s Chrome out of Claude Desktop’s status', async () => {
    const shell = fakeBridge();
    const store = new DesktopStatuses(shell.bridge);
    store.subscribe(() => {});
    shell.send({ instance: 'work', phase: 'running' });
    shell.send({ instance: 'work', app: 'chrome', phase: 'closed' });
    shell.send({ instance: 'side', app: 'chrome', phase: 'opening' });
    await shell.answer([{ instance: 'lab', app: 'chrome', phase: 'running' }]);
    expect(store.get('work')?.phase).toBe('running');
    expect(store.get('side')).toBeNull();
    expect(store.get('lab')).toBeNull();
  });

  it('forgets an account once its windows are closed', async () => {
    const shell = fakeBridge();
    const store = new DesktopStatuses(shell.bridge);
    store.subscribe(() => {});
    await shell.answer([]);
    shell.send({ instance: 'work', phase: 'running' });
    shell.send({ instance: 'work', phase: 'closed' });
    expect(store.get('work')).toBeNull();
  });

  it('keeps statuses for accounts nobody shows within bounds', async () => {
    const shell = fakeBridge();
    const store = new DesktopStatuses(shell.bridge);
    store.subscribe(() => {});
    await shell.answer([]);
    for (let index = 0; index < 100; index += 1) {
      shell.send({ instance: `stale-${index}`, phase: 'running' });
    }
    expect(store.get('stale-0')).toBeNull();
    expect(store.get('stale-99')?.phase).toBe('running');
  });

  it('remembers a failed open, and lets it go when tried again', async () => {
    const shell = fakeBridge();
    const store = new DesktopStatuses(shell.bridge);
    store.subscribe(() => {});
    await shell.answer([]);
    const error = { code: 'internal' as const, message: 'x' };
    store.fail('work', error);
    expect(store.get('work')).toEqual({ instance: 'work', phase: 'failed', error });
    // The shell's own failure is kept as it said it.
    shell.send({ instance: 'work', phase: 'failed', error: { code: 'busy', message: 'y' } });
    store.fail('work', error);
    expect(store.get('work')?.error?.code).toBe('busy');
    store.forgetFailure('work');
    expect(store.get('work')).toBeNull();
  });

  it('keeps no failure for an open refused because another Claude Manager shows it', async () => {
    const shell = fakeBridge();
    const store = new DesktopStatuses(shell.bridge);
    store.subscribe(() => {});
    const elsewhere = {
      code: 'busy' as const,
      message: 'Claude Desktop is already open for this account',
      params: { account: '1', reason: 'open_elsewhere' },
    };
    shell.send({ instance: 'work', phase: 'starting' });
    shell.send({ instance: 'work', phase: 'failed', error: elsewhere });
    await shell.answer([
      { instance: 'side', phase: 'failed', error: elsewhere },
      { instance: 'lab', phase: 'failed', error: { code: 'busy', message: 'y' } },
    ]);
    expect(store.get('work')).toBeNull();
    expect(store.get('side')).toBeNull();
    // Any other failure stays to be explained under the account.
    expect(store.get('lab')?.phase).toBe('failed');
  });

  it('lets one hear every status as it comes, also those that leave nothing here', () => {
    const shell = fakeBridge();
    const store = new DesktopStatuses(shell.bridge);
    const heard: string[] = [];
    const stop = store.hear(({ instance, phase }) => heard.push(`${instance} ${phase}`));
    expect(shell.bridge.onStatus).toHaveBeenCalledTimes(1);
    const elsewhere = {
      code: 'busy' as const,
      message: 'Claude Desktop is already open for this account',
      params: { reason: 'open_elsewhere' },
    };
    shell.send({ instance: 'work', phase: 'opening' });
    shell.send({ instance: 'work', phase: 'failed', error: elsewhere });
    shell.send({ instance: 'work', phase: 'closed' });
    shell.send({ instance: 'work', app: 'chrome', phase: 'running' });
    expect(heard).toEqual(['work opening', 'work failed', 'work closed']);
    stop();
    shell.send({ instance: 'work', phase: 'running' });
    expect(heard).toHaveLength(3);
    expect(store.get('work')?.phase).toBe('running');
  });

  it('shows nothing when the shell cannot list them', async () => {
    const bridge: DesktopAppBridge = {
      isSupported: true,
      open: async () => {},
      statuses: () => Promise.reject(new Error('no such command')),
      onStatus: () => () => {},
    };
    const store = new DesktopStatuses(bridge);
    store.subscribe(() => {});
    await Promise.resolve();
    expect(store.get('work')).toBeNull();
  });
});
