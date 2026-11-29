import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { ids, sampleInstance } from '@/test/fixtures';
import { desktopInUse, desktopUnavailable, hasLiveTabs } from './startSides';

afterEach(() => useTerminalStore.getState().closeAll());

describe('the two sides of an account', () => {
  it('count 桌面版 as in use from the moment it starts until it closes or fails', () => {
    for (const phase of ['starting', 'installing', 'opening', 'running'] as const) {
      expect(desktopInUse({ instance: ids.work, phase }), phase).toBe(true);
    }
    expect(desktopInUse({ instance: ids.work, phase: 'failed' })).toBe(false);
    expect(desktopInUse(null)).toBe(false);
  });

  it('count only tabs whose session runs or is on its way, of that account', () => {
    const store = useTerminalStore.getState();
    const ended = store.openTab(2, 'shell', '/tmp/app');
    store.updateTab(ended, { phase: 'exited' });
    store.openTab(1, 'shell', '/tmp/app');
    expect(hasLiveTabs(2)).toBe(false);
    expect(hasLiveTabs(1)).toBe(true);
  });

  it('say why 桌面版 can’t be picked, as the account’s own button would be off', () => {
    const view = sampleInstance('research');
    expect(desktopUnavailable(view, { supported: true, busy: false })).toBeNull();
    expect(desktopUnavailable(view, { supported: false, busy: false })).toBe('unsupported');
    expect(desktopUnavailable(view, { supported: true, busy: true })).toBe('preparing');
    const stopping = { ...view, status: { ...view.status, state: { kind: 'stopping' as const } } };
    expect(desktopUnavailable(stopping, { supported: true, busy: false })).toBe('busy');
  });
});
