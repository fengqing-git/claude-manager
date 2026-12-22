import { act, screen } from '@testing-library/react';
import { useState } from 'react';
import { expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { rememberReport } from '@/ipc/proxyChecks';
import type { ProxyCheck } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useExitTest } from './useExitTest';

const FOUND: ProxyCheck = { exitIp: '203.0.113.9', country: 'US', location: null, latencyMs: 1 };

function Form() {
  const [isShown, setShown] = useState(false);
  const isTesting = useExitTest(isShown ? ids.companyTokyo : null, true);
  if (isShown) return <p>{isTesting ? 'testing' : 'over'}</p>;
  return (
    <button type="button" onClick={() => setShown(true)}>
      show
    </button>
  );
}

it.each([
  ['nothing is known of the exit', null, 1],
  ['its country alone does not tell the time zone', 'US', 1],
  ['its country has one time zone', 'JP', 0],
])('tests a proxy only while its time zone is not known: %s', async (_, country, expected) => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client);
  let tests = 0;
  let answer = () => {};
  connection.client.call = ((method, params) => {
    if (method !== 'proxy.recheck') return original(method, params);
    tests += 1;
    return new Promise((resolve) => {
      answer = () => resolve(FOUND);
    });
  }) as typeof connection.client.call;
  const { user, queryClient, unmount } = renderWithProviders(<Form />, { connection });
  const show = await screen.findByRole('button', { name: 'show' });
  if (country) {
    act(() =>
      rememberReport(queryClient, ids.companyTokyo, {
        state: 'healthy',
        exitIp: '203.0.113.9',
        country,
        latencyMs: 1,
        checkedAt: null,
        error: null,
      }),
    );
  }
  await user.click(show);
  if (expected > 0) {
    expect(await screen.findByText('testing')).toBeVisible();
    act(() => answer());
  }
  // Once is enough, though this proxy never tells more than its country.
  expect(await screen.findByText('over')).toBeVisible();
  expect(tests).toBe(expected);
  unmount();
});
