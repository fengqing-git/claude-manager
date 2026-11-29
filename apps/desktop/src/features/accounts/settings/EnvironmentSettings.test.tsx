import { act, screen, waitFor } from '@testing-library/react';
import { expect, it } from 'vitest';
import { getUiPreferences, setUiPreferences } from '@/app/uiPreferences';
import { createMockConnection } from '@/ipc/mock';
import { rememberReport } from '@/ipc/proxyChecks';
import { useInstanceById } from '@/ipc/queries';
import type { UpdateInstance } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { trackProxyRegionUpdate } from '../proxyRegionUpdates';
import { useFollowProxyRegion } from '../useFollowProxyRegion';
import { EnvironmentSettings } from './EnvironmentSettings';

function deferred() {
  let resolve = () => {};
  const promise = new Promise<void>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

it('applies one shared environment patch and turns off proxy following after success', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const calls: UpdateInstance[] = [];
  const original = connection.client.call.bind(connection.client);
  connection.client.call = ((method, params) => {
    if (method === 'instance.update') calls.push(params as UpdateInstance);
    return original(method, params);
  }) as typeof connection.client.call;
  setUiPreferences({ followProxyRegion: { [ids.work]: true } });
  function Editor() {
    const view = useInstanceById(ids.work);
    return view && <EnvironmentSettings view={view} />;
  }
  const { user, unmount } = renderWithProviders(<Editor />, { connection });
  const timezone = await screen.findByRole('combobox', { name: '時區' });
  expect(screen.getByText(/時區與語言同步套用到沙箱和帳號瀏覽器/)).toBeVisible();
  expect(screen.getByText(/開啟中的帳號瀏覽器會在套用後關閉/)).toBeVisible();
  await user.clear(timezone);
  await user.type(timezone, 'Chicago');
  await user.click(await screen.findByRole('option', { name: 'America/Chicago' }));
  expect(calls).toEqual([]);
  expect(screen.getByText(/套用後不再跟隨代理伺服器/)).toBeVisible();
  await user.click(screen.getByRole('button', { name: '套用' }));
  await waitFor(() => expect(calls).toHaveLength(1));
  expect(calls[0]).toEqual({
    id: ids.work,
    patch: {
      timezone: 'America/Chicago',
      locale: sampleInstance('work').instance.environment.locale,
    },
  });
  await waitFor(() => expect(getUiPreferences().followProxyRegion[ids.work]).toBe(false));
  expect(await screen.findByRole('status')).toHaveTextContent('已套用');
  unmount();
});

it('waits for an existing automatic update before sending the manual choice for the same account', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client);
  const automatic = deferred();
  const otherAccount = deferred();
  const updates: string[] = [];
  connection.client.call = ((method, params) => {
    if (method === 'instance.update') {
      const request = params as UpdateInstance;
      if (request.id === ids.work && request.patch.timezone === 'America/Los_Angeles') {
        updates.push('automatic');
        return automatic.promise.then(() => original(method, params));
      }
      if (request.id === ids.work) updates.push('manual');
    }
    return original(method, params);
  }) as typeof connection.client.call;
  setUiPreferences({ followProxyRegion: { [ids.work]: true } });
  function Editor() {
    useFollowProxyRegion();
    const view = useInstanceById(ids.work);
    return view && <EnvironmentSettings view={view} />;
  }
  const { user, queryClient, unmount } = renderWithProviders(<Editor />, { connection });
  try {
    const timezone = await screen.findByRole('combobox', { name: '時區' });
    await user.clear(timezone);
    await user.type(timezone, 'Chicago');
    await user.click(await screen.findByRole('option', { name: 'America/Chicago' }));
    trackProxyRegionUpdate(ids.personal, otherAccount.promise);
    await act(async () =>
      rememberReport(queryClient, ids.companyTokyo, {
        state: 'healthy',
        exitIp: '216.36.124.138',
        country: 'US',
        latencyMs: 1,
        checkedAt: null,
        error: null,
        location: {
          country: 'United States',
          countryCode: 'US',
          region: 'California',
          city: 'Los Angeles',
          timezone: 'America/Los_Angeles',
          source: 'ipwho.is',
        },
      }),
    );
    await waitFor(() => expect(updates).toEqual(['automatic']));
    await user.click(screen.getByRole('button', { name: '套用' }));
    expect(getUiPreferences().followProxyRegion[ids.work]).toBe(false);
    expect(updates).toEqual(['automatic']);
    expect(screen.getByRole('button', { name: '套用' })).toBeDisabled();
    await act(async () => automatic.resolve());
    await waitFor(() => expect(updates).toEqual(['automatic', 'manual']));
    await screen.findByText('已套用');
    const saved = await connection.client.call('instance.get', { instance: ids.work });
    expect(saved.instance.environment.timezone).toBe('America/Chicago');
    expect(timezone).toHaveValue('America/Chicago');
  } finally {
    automatic.resolve();
    otherAccount.resolve();
    unmount();
  }
});
