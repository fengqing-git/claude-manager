import { describe, expect, it } from 'vitest';
import type { ConversationSyncStatus } from '@/ipc/types';
import { accountSync } from './conversationSync';

const status = (patch: Partial<ConversationSyncStatus>): ConversationSyncStatus => ({
  instance: '0192f7a0-0001-7000-8000-000000000001',
  state: 'syncing',
  projects: 4,
  error: null,
  problem: null,
  ...patch,
});

describe('how an account’s conversation sync is shown', () => {
  it('follows the switches first, then whether Linux runs', () => {
    expect(accountSync(false, true, 'running', status({}))).toEqual({ kind: 'paused' });
    expect(accountSync(true, false, 'running', status({}))).toEqual({ kind: 'off' });
    expect(accountSync(true, true, 'starting', status({}))).toEqual({ kind: 'starting' });
    for (const linux of ['stopped', 'stopping', 'failed', 'deleting'] as const) {
      expect(accountSync(true, true, linux, status({ state: 'stopped' }))).toEqual({
        kind: 'stopped',
      });
    }
  });

  it('then takes what the daemon last said', () => {
    expect(accountSync(true, true, 'running', status({}))).toEqual({
      kind: 'syncing',
      projects: 4,
      problem: null,
      detail: null,
    });
    const failed = status({ state: 'failed', projects: null, problem: 'notMounted', error: 'x' });
    expect(accountSync(true, true, 'running', failed)).toEqual({
      kind: 'failed',
      problem: 'notMounted',
      detail: 'x',
    });
    const behind = status({ state: 'off', projects: null });
    for (const said of [undefined, behind]) {
      expect(accountSync(true, true, 'running', said)).toEqual({
        kind: 'syncing',
        projects: null,
        problem: null,
        detail: null,
      });
    }
  });
});
