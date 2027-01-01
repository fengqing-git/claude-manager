import { act, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import { useInstances } from '@/ipc/queries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { canAskQuota, useFreshQuota } from './useFreshQuota';

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function Quota() {
  const view = useInstances().data?.find(({ instance }) => instance.id === ids.personal) ?? null;
  useFreshQuota(view);
  return <p>{view ? String(canAskQuota(view)) : ''}</p>;
}

async function look(which: MockAgyCase, isRead = true) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(2, which);
  if (!isRead) {
    const real = connection.client.call.bind(connection.client);
    connection.client.call = (async (method: string, params: never) => {
      const answer = await real(method as 'instance.quota', params);
      return method === 'instance.quota' ? { ...answer, providers: [] } : answer;
    }) as typeof connection.client.call;
  }
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<Quota />, { connection });
  await waitFor(() => expect(view.container).toHaveTextContent(/true|false/));
  await act(() => vi.advanceTimersByTimeAsync(500));
  const asked = call.mock.calls.filter(([method]) => method.endsWith('.refresh'));
  return { ...view, asked };
}

describe('the quota of an account that is looked at', () => {
  it('is asked of Antigravity where a Google account is signed in and nothing was read', async () => {
    const { asked, unmount } = await look('account', false);
    expect(asked).toEqual([
      ['provider.refresh', { instance: ids.personal, provider: 'antigravity' }],
    ]);
    unmount();
  });

  it('is asked once of each, though one answers before the other', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.agy.play(2, 'account');
    connection.scenarios.codex.play(2, 'signedIn');
    const real = connection.client.call.bind(connection.client);
    const asked: string[] = [];
    let hasCodex = false;
    connection.client.call = (async (method: 'instance.quota', params: never) => {
      const name = method as string;
      if (name.endsWith('.refresh')) asked.push(name);
      // Antigravity takes its time.
      if (name === 'provider.refresh') return new Promise(() => {});
      const answer = await real(method, params);
      if (name === 'codex.refresh') hasCodex = true;
      if (name !== 'instance.quota') return answer;
      return { ...answer, providers: [], ...(hasCodex ? {} : { codex: undefined }) };
    }) as typeof connection.client.call;
    const { container, unmount } = renderWithProviders(<Quota />, { connection });
    await waitFor(() => expect(container).toHaveTextContent('true'));
    await act(() => vi.advanceTimersByTimeAsync(2000));
    expect(hasCodex).toBe(true);
    expect([...asked].sort()).toEqual(['codex.refresh', 'provider.refresh']);
    unmount();
  });

  it('is not asked for again while what was read is new', async () => {
    const { asked, container, unmount } = await look('account');
    expect(container).toHaveTextContent('true');
    expect(asked).toEqual([]);
    unmount();
  });

  it.each(['apiKey', 'signedOut', 'suspended', 'installing'] as const)(
    'is nobody’s to say: %s',
    async (which) => {
      const { asked, container, unmount } = await look(which, false);
      expect(container).toHaveTextContent('false');
      expect(asked).toEqual([]);
      unmount();
    },
  );
});
