import { afterEach, describe, expect, it } from 'vitest';
import type { ChatHost, ChatHostRecovery } from '@/ipc/types';
import { holdChatHost, releaseChatHost } from './chatHosts';
import { useHostRecoveries } from './hostRecovery';

const CLIENT = { call: async () => null } as never;

function host(id: string, recovery?: ChatHostRecovery): ChatHost {
  return {
    id,
    instance: '0194e3a0-0000-7000-8000-000000000001',
    cwd: '/work',
    record: {},
    revision: 1,
    appVersion: '0.1.0',
    state: { kind: 'live' },
    terminal: null,
    bridge: null,
    engine: 'daemon',
    chat: null,
    ...(recovery ? { recovery } : {}),
  };
}

const rebuilding: ChatHostRecovery = {
  state: 'rebuilding',
  cause: 'claudeEnded',
  attempt: 1,
  at: '2026-11-21T08:00:00Z',
};

const recoveryOf = (tabId: string) => useHostRecoveries.getState().tabs[tabId] ?? null;

afterEach(() => {
  releaseChatHost('tab-1');
  useHostRecoveries.setState({ tabs: {} });
});

describe('a chat tab’s recovery', () => {
  it('follows its host while it is rebuilt and lets go once the new claude is there', () => {
    holdChatHost('tab-1', host('h1'), CLIENT);
    expect(recoveryOf('tab-1')).toBeNull();
    holdChatHost('tab-1', host('h1', rebuilding), CLIENT);
    expect(recoveryOf('tab-1')).toEqual(rebuilding);
    holdChatHost('tab-1', host('h1', { ...rebuilding, attempt: 2 }), CLIENT);
    expect(recoveryOf('tab-1')?.attempt).toBe(2);
    holdChatHost('tab-1', host('h1'), CLIENT);
    expect(recoveryOf('tab-1')).toBeNull();
  });

  it('keeps a stopped one after its host is gone, until the tab carries on in another', () => {
    const stopped: ChatHostRecovery = { ...rebuilding, state: 'stopped', attempt: 3 };
    holdChatHost('tab-1', host('h1', stopped), CLIENT);
    releaseChatHost('tab-1');
    expect(recoveryOf('tab-1')).toEqual(stopped);
    holdChatHost('tab-1', host('h2'), CLIENT);
    expect(recoveryOf('tab-1')).toBeNull();
  });
});
