import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import type { UpdateInstance } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { EnvironmentSettings } from './EnvironmentSettings';

function openEditor(id: string) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const calls: UpdateInstance[] = [];
  const original = connection.client.call.bind(connection.client);
  connection.client.call = ((method, params) => {
    if (method === 'instance.update') calls.push(params as UpdateInstance);
    return original(method, params);
  }) as typeof connection.client.call;
  function Editor() {
    const view = useInstanceById(id);
    return view && <EnvironmentSettings view={view} />;
  }
  return { ...renderWithProviders(<Editor />, { connection }), calls };
}

const AWAITS_PROXY = '等代理連上後再定';

describe('the time zone and language chosen by hand', () => {
  it('go out as one change, which stops following the proxy', async () => {
    const { user, connection, calls, unmount } = openEditor(ids.work);
    // Work follows its proxy, whose place is confirmed.
    await connection.client.call('instance.update', {
      id: ids.work,
      patch: { followProxyRegion: true },
    });
    await waitFor(
      async () => {
        const { instance } = await connection.client.call('instance.get', { instance: ids.work });
        expect(instance.isTimezoneSettled).toBe(true);
      },
      { timeout: 3000 },
    );
    calls.length = 0;

    const timezone = await screen.findByRole('combobox', { name: '時區' });
    await waitFor(() => expect(timezone).toHaveValue('Asia/Tokyo'));
    // An open Chrome follows the time zone at once, its language only when reopened.
    expect(screen.getByText(/時區馬上生效，語言要重新打開 Chrome 才會變/)).toBeVisible();
    await user.clear(timezone);
    await user.type(timezone, 'Chicago');
    await user.click(await screen.findByRole('option', { name: 'America/Chicago' }));
    expect(calls).toEqual([]);
    expect(screen.getByText(/套用後不再跟隨代理伺服器/)).toBeVisible();
    await user.click(screen.getByRole('button', { name: '套用' }));
    await waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0]).toEqual({
      id: ids.work,
      patch: { timezone: 'America/Chicago', locale: 'ja_JP.UTF-8', followProxyRegion: false },
    });
    expect(await screen.findByRole('status')).toHaveTextContent('已套用');
    const { instance } = await connection.client.call('instance.get', { instance: ids.work });
    expect(instance).toMatchObject({ followProxyRegion: false, isTimezoneSettled: true });
    unmount();
  }, 20_000);

  it('never show the time zone of an account whose proxy has not told it yet', async () => {
    const { user, calls, unmount } = openEditor(ids.research);
    const provisional = sampleInstance('research').instance.environment;
    const timezone = await screen.findByRole('combobox', { name: '時區' });
    expect(timezone).toHaveValue('');
    expect(timezone).toHaveAttribute('placeholder', AWAITS_PROXY);
    expect(screen.queryByText(provisional.timezone)).toBeNull();

    // A language alone would start it with a time zone nobody chose.
    await user.click(screen.getByRole('button', { name: /地區與語言/ }));
    await user.click(await screen.findByRole('option', { name: /^日文/ }));
    expect(screen.getByRole('button', { name: '套用' })).toBeDisabled();
    expect(screen.getByText('也選好時區才能套用')).toBeVisible();

    await user.type(timezone, 'Taipei');
    await user.click(await screen.findByRole('option', { name: 'Asia/Taipei' }));
    await user.click(screen.getByRole('button', { name: '套用' }));
    await waitFor(() =>
      expect(calls).toEqual([
        {
          id: ids.research,
          patch: { timezone: 'Asia/Taipei', locale: 'ja_JP.UTF-8', followProxyRegion: false },
        },
      ]),
    );
    await waitFor(() => expect(timezone).toHaveValue('Asia/Taipei'));
    unmount();
  }, 20_000);
});
