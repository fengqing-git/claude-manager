import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it, vi } from 'vitest';
import { ids, sampleSnapshot } from '@/test/fixtures';
import { openAccountBrowser } from './browser';
import { applyEvent } from './events';
import { createMockConnection } from './mock';
import { queryKeys } from './queryKeys';
import type { BrowserStatus } from './types';

function running(instance: string): BrowserStatus {
  return { instance, state: 'running', unavailable: null, error: null, fingerprintVersion: 1 };
}

describe('account browser cache and RPC', () => {
  it('replaces browser state on snapshots and keeps account events separate', () => {
    const cache = new QueryClient();
    const snapshot = sampleSnapshot();
    applyEvent(cache, { event: 'snapshot', data: { ...snapshot, browsers: [running(ids.work)] } });
    applyEvent(cache, { event: 'browser.status', data: running(ids.research) });
    expect(cache.getQueryData(queryKeys.browser(ids.work))).toEqual(running(ids.work));
    expect(cache.getQueryData(queryKeys.browser(ids.research))).toEqual(running(ids.research));
    const blocked: BrowserStatus = {
      ...running(ids.work),
      state: 'blocked',
      unavailable: 'isolationUnavailable',
    };
    applyEvent(cache, { event: 'snapshot', data: { ...snapshot, browsers: [blocked] } });
    expect(cache.getQueryData(queryKeys.browser(ids.work))).toEqual(blocked);
    expect(cache.getQueryData(queryKeys.browser(ids.research))).toBeNull();
  });

  it('drops a deleted account and ignores its late browser status', () => {
    const cache = new QueryClient();
    applyEvent(cache, {
      event: 'snapshot',
      data: { ...sampleSnapshot(), browsers: [running(ids.work)] },
    });
    applyEvent(cache, { event: 'instance.removed', data: { id: ids.work } });
    applyEvent(cache, { event: 'browser.status', data: running(ids.work) });
    expect(cache.getQueryData(queryKeys.browser(ids.work))).toBeUndefined();
  });

  it('uses browser.open and keeps the sign-in URL out of cache and mutation metadata', async () => {
    const connection = createMockConnection({ live: false, latency: 0, browserTestMode: true });
    const cache = new QueryClient();
    const call = vi.spyOn(connection.client, 'call');
    const url = 'https://claude.ai/oauth/authorize?state=private-test-value';
    try {
      const result = await openAccountBrowser(connection.client, cache, ids.research, url);
      expect(call).toHaveBeenCalledWith('browser.open', { instance: ids.research, url });
      expect(result.state).toBe('running');
      expect(cache.getQueryData(queryKeys.browser(ids.research))).toEqual(result);
      expect(cache.getMutationCache().getAll()).toEqual([]);
      expect(JSON.stringify(cache.getQueryData(queryKeys.browser(ids.research)))).not.toContain(
        'private-test-value',
      );
    } finally {
      connection.dispose();
    }
  });
});
